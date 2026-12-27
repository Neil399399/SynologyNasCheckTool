//! Reads and interprets Hyper Backup and Active Backup for Business (ABB) status.
//!
//! These are internal DSM APIs. The code meanings come from community projects and are
//! unverified on real hardware, so unseen values are "Unknown" and raw responses are kept.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use serde_json::{Value, json};

use crate::dsm::{DsmClient, Error, Result};
use crate::hardware::{self, Hardware};

const ABB_SUCCESS: i64 = 2;
const ABB_ACTION_BACKUP: i64 = 1;
const PAGE_SIZE: usize = 200;
const MAX_PAGES: usize = 50;
const HB_FIELDS_BASIC: [&str; 5] = [
    "last_bkp_time",
    "next_bkp_time",
    "last_bkp_result",
    "is_modified",
    "last_bkp_progress",
];
const HB_FIELDS_EXTRA: [&str; 4] = [
    "last_bkp_end_time",
    "last_bkp_success_time",
    "last_bkp_error",
    "last_bkp_error_code",
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Section<T> {
    /// The NAS does not provide this package's API.
    Missing,
    Failed(String),
    Read(T),
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub hyper_backup: Section<Vec<HyperBackupTask>>,
    pub active_backup: Section<ActiveBackup>,
    pub hardware: Section<Hardware>,
}

#[derive(Debug, Serialize)]
pub struct HyperBackupTask {
    pub task: Value,
    pub status: std::result::Result<Value, String>,
}

#[derive(Debug, Serialize)]
pub struct ActiveBackup {
    pub tasks: Vec<AbbTask>,
    pub warnings: Vec<String>,
    /// Whether all history was read. If not, a missing success does not mean there was none.
    pub history_complete: bool,
    /// Whether per-device results were read.
    pub devices_read: bool,
}

#[derive(Debug, Serialize)]
pub struct AbbTask {
    pub task: Value,
    pub last_result: Option<Value>,
    pub last_success: Option<Value>,
    pub devices: Vec<AbbDevice>,
    pub details: Vec<Value>,
}

#[derive(Debug, Serialize)]
pub struct AbbDevice {
    pub device: Value,
    pub last: Option<Value>,
    pub last_success: Option<Value>,
}

impl Report {
    pub fn is_complete(&self) -> bool {
        let hyper_backup = matches!(&self.hyper_backup,
            Section::Read(tasks) if tasks.iter().all(|t| t.status.is_ok()));
        let active_backup = matches!(&self.active_backup,
            Section::Read(abb) if abb.warnings.is_empty());
        let hardware = matches!(&self.hardware,
            Section::Read(hardware) if hardware.warnings.is_empty());
        hyper_backup && active_backup && hardware
    }
}

/// Reads both packages and the NAS itself. One failing does not affect the others.
pub async fn read(client: &DsmClient, now: i64, days: u32) -> Report {
    let hyper_backup = if client.has("SYNO.Backup.Task") {
        section(read_hyper_backup(client).await)
    } else {
        Section::Missing
    };
    let active_backup = if client.has("SYNO.ActiveBackup.Task") {
        section(read_active_backup(client, now, days).await)
    } else {
        Section::Missing
    };
    let hardware = if hardware::is_available(client) {
        section(hardware::read(client).await)
    } else {
        Section::Missing
    };
    Report {
        hyper_backup,
        active_backup,
        hardware,
    }
}

fn section<T>(result: Result<T>) -> Section<T> {
    match result {
        Ok(value) => Section::Read(value),
        Err(error) => Section::Failed(error.to_string()),
    }
}

/// Takes a required list field. If it is missing the API changed; that is not "no tasks".
fn take_list(data: &mut Value, key: &str) -> Result<Vec<Value>> {
    require_list(data, key)?;
    Ok(data[key]
        .as_array_mut()
        .map(std::mem::take)
        .unwrap_or_default())
}

pub(crate) fn require_list(data: &Value, key: &str) -> Result<()> {
    if data[key].is_array() {
        return Ok(());
    }
    Err(Error::Other(format!(
        "the response has no {key}; the DSM API may have changed"
    )))
}

async fn read_hyper_backup(client: &DsmClient) -> Result<Vec<HyperBackupTask>> {
    let mut listing = client.call("SYNO.Backup.Task", "list", json!({})).await?;
    let mut tasks = Vec::new();
    for task in take_list(&mut listing, "task_list")? {
        let status = hyper_backup_status(client, &task["task_id"])
            .await
            .map_err(|e| e.to_string());
        tasks.push(HyperBackupTask { task, status });
    }
    Ok(tasks)
}

async fn hyper_backup_status(client: &DsmClient, task_id: &Value) -> Result<Value> {
    let query = |fields: Vec<&str>| {
        let params = json!({"task_id": task_id, "blOnline": false, "additional": fields});
        client.call("SYNO.Backup.Task", "status", params)
    };
    match query([&HB_FIELDS_BASIC[..], &HB_FIELDS_EXTRA].concat()).await {
        // Older versions may reject the newer fields.
        Err(Error::Api { .. }) => query(HB_FIELDS_BASIC.to_vec()).await,
        other => other,
    }
}

/// What the last run of a task ended with. Codes never seen before are `Unknown`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Success,
    Partial,
    Failed,
    DestinationError,
    Canceled,
    Suspended,
    NoBackup,
    NeverRun,
    Running,
    Checking,
    Unknown,
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Success => "Success",
            Self::Partial => "Partial success",
            Self::Failed => "Failed",
            Self::DestinationError => "Destination error",
            Self::Canceled => "Canceled",
            Self::Suspended => "Suspended",
            Self::NoBackup => "No backup",
            Self::NeverRun => "Never run",
            Self::Running => "Running",
            Self::Checking => "Checking integrity",
            Self::Unknown => "Unknown",
        }
    }
}

/// Checks state, then status, then last_bkp_result, as the Hyper Backup UI does.
pub fn hyper_backup_outcome(status: &Value) -> Outcome {
    match status["state"].as_str() {
        Some("backupable") => {}
        Some("error_detect") => return Outcome::Checking,
        Some("unauth" | "endofservice" | "broken" | "restore_only") => {
            return Outcome::DestinationError;
        }
        _ => return Outcome::Unknown,
    }
    if !matches!(status["status"].as_str(), None | Some("" | "none")) {
        return Outcome::Running;
    }
    if status["is_modified"] == true {
        return Outcome::Unknown;
    }
    match status["last_bkp_result"].as_str() {
        Some("done" | "success") => Outcome::Success,
        Some("partial") => Outcome::Partial,
        Some("failed" | "cksum_failed" | "version_delete_failed") => Outcome::Failed,
        Some("dest_missing") => Outcome::DestinationError,
        Some("cancel") => Outcome::Canceled,
        Some("suspend") => Outcome::Suspended,
        Some("none") => Outcome::NeverRun,
        Some("backingup" | "resuming") => Outcome::Running,
        _ => Outcome::Unknown,
    }
}

pub fn abb_outcome(result: &Value) -> Outcome {
    match result["status"].as_i64() {
        Some(ABB_SUCCESS) => Outcome::Success,
        Some(3) => Outcome::Partial,
        Some(4) => Outcome::Failed,
        Some(5) => Outcome::Canceled,
        Some(6) => Outcome::NoBackup,
        _ => Outcome::Unknown,
    }
}

fn newest<'a>(rows: impl IntoIterator<Item = &'a Value>) -> Option<Value> {
    rows.into_iter()
        .max_by_key(|row| {
            let end = row["time_end"].as_i64().filter(|t| *t > 0);
            end.or(row["time_start"].as_i64()).unwrap_or(0)
        })
        .cloned()
}

fn newest_success(rows: &[&Value]) -> Option<Value> {
    newest(
        rows.iter()
            .copied()
            .filter(|row| row["status"] == ABB_SUCCESS),
    )
}

/// Returns (runs within the period, whether all of them were read).
async fn abb_history(client: &DsmClient, since: i64) -> Result<(Vec<Value>, bool)> {
    let mut seen = HashSet::new();
    let mut results = Vec::new();
    for page in 0..MAX_PAGES {
        let params = json!({"offset": page * PAGE_SIZE, "limit": PAGE_SIZE,
                            "filter": {"from_timestamp": since}});
        let mut data = client
            .call("SYNO.ActiveBackup.Log", "list_result", params)
            .await?;
        let rows = take_list(&mut data, "results")?;
        let (count, before) = (rows.len(), results.len());
        results.extend(
            rows.into_iter()
                .filter(|row| seen.insert(row["result_id"].as_i64())),
        );
        if count < PAGE_SIZE {
            return Ok((results, true));
        }
        if results.len() == before {
            break;
        }
    }
    Ok((results, false))
}

async fn abb_transfers(
    client: &DsmClient,
    since: i64,
    now: i64,
) -> Result<HashMap<i64, Vec<Value>>> {
    let params = json!({"time_start": since, "time_end": now});
    let mut data = client
        .call(
            "SYNO.ActiveBackup.Overview",
            "list_device_transfer_size",
            params,
        )
        .await?;
    let mut transfers = HashMap::new();
    for mut item in take_list(&mut data, "device_list")? {
        if let Some(id) = item["device"]["device_id"].as_i64() {
            transfers.insert(id, take_list(&mut item, "transfer_list")?);
        }
    }
    Ok(transfers)
}

async fn read_active_backup(client: &DsmClient, now: i64, days: u32) -> Result<ActiveBackup> {
    let since = now - i64::from(days) * 86400;
    let params = json!({"load_status": true, "load_result": true, "load_devices": true,
                        "load_versions": false, "filter": {}});
    let mut listing = client
        .call("SYNO.ActiveBackup.Task", "list", params)
        .await?;
    let tasks = take_list(&mut listing, "tasks")?;
    let mut warnings = Vec::new();

    let (history, history_complete) = match abb_history(client, since).await {
        Ok((rows, complete)) => {
            if !complete {
                warnings.push("history was not fully read; last success times may be wrong".into());
            }
            (rows, complete)
        }
        Err(error) => {
            warnings.push(format!("cannot read history: {error}"));
            (Vec::new(), false)
        }
    };
    let transfers = abb_transfers(client, since, now).await;
    if let Err(error) = &transfers {
        warnings.push(format!("cannot read per-device results: {error}"));
    }
    let devices_read = transfers.is_ok();
    let transfers = transfers.unwrap_or_default();

    let mut report = Vec::new();
    for mut task in tasks {
        let runs: Vec<&Value> = history
            .iter()
            .filter(|row| {
                row["task_id"] == task["task_id"] && row["job_action"] == ABB_ACTION_BACKUP
            })
            .collect();
        let last_result = Some(task["last_result"].take())
            .filter(|row| row["result_id"].is_i64() && row["job_action"] == ABB_ACTION_BACKUP)
            .or_else(|| newest(runs.iter().copied()));
        let run_ids: HashSet<i64> = runs
            .iter()
            .copied()
            .chain(&last_result)
            .filter_map(|row| row["result_id"].as_i64())
            .collect();

        let mut devices = Vec::new();
        for device in task["devices"].as_array().into_iter().flatten() {
            // A device can belong to several tasks; keep only this task's runs.
            let rows: Vec<&Value> = device["device_id"]
                .as_i64()
                .and_then(|id| transfers.get(&id))
                .into_iter()
                .flatten()
                .filter(|row| {
                    row["result_id"]
                        .as_i64()
                        .is_some_and(|id| run_ids.contains(&id))
                })
                .collect();
            devices.push(AbbDevice {
                device: device.clone(),
                last: newest(rows.iter().copied()),
                last_success: newest_success(&rows),
            });
        }

        let mut details = Vec::new();
        if let Some(last) = last_result
            .as_ref()
            .filter(|row| row["status"] != ABB_SUCCESS)
        {
            let params = json!({"result_id": last["result_id"], "limit": 500});
            let detail = client
                .call("SYNO.ActiveBackup.Log", "list_result_detail", params)
                .await;
            match detail.and_then(|mut data| take_list(&mut data, "result_detail_list")) {
                Ok(rows) => details = rows,
                Err(error) => {
                    let name = task["task_name"].as_str().unwrap_or("unnamed");
                    warnings.push(format!("{name}: cannot read error details: {error}"));
                }
            }
        }
        report.push(AbbTask {
            last_success: newest_success(&runs),
            task,
            last_result,
            devices,
            details,
        });
    }
    Ok(ActiveBackup {
        tasks: report,
        warnings,
        history_complete,
        devices_read,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyper_backup_outcomes() {
        let outcome = |state: &str, status: &str, result: &str| {
            hyper_backup_outcome(
                &json!({"state": state, "status": status, "last_bkp_result": result}),
            )
        };
        assert_eq!(outcome("backupable", "none", "done"), Outcome::Success);
        assert_eq!(outcome("backupable", "none", "partial"), Outcome::Partial);
        assert_eq!(outcome("backupable", "backup", "done"), Outcome::Running);
        assert_eq!(outcome("backupable", "none", "new"), Outcome::Unknown);
        assert_eq!(outcome("new", "none", "done"), Outcome::Unknown);
        assert_eq!(
            outcome("restore_only", "none", "done"),
            Outcome::DestinationError
        );
        let modified = json!({"state": "backupable", "status": "none",
                              "last_bkp_result": "done", "is_modified": true});
        assert_eq!(hyper_backup_outcome(&modified), Outcome::Unknown);
    }
}

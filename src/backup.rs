//! 讀取並判讀 Hyper Backup 與 Active Backup for Business（ABB）的狀態。
//!
//! 用到的是 DSM 內部 API，代碼對照來自社群整理，尚未在實機驗證，
//! 所以沒見過的值一律標「未知」，並保留原始回應。

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use serde_json::{Value, json};

use crate::dsm::{DsmClient, Error, Result};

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
    /// NAS 沒有提供這個套件的 API。
    Missing,
    Failed(String),
    Read(T),
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub hyper_backup: Section<Vec<HyperBackupTask>>,
    pub active_backup: Section<ActiveBackup>,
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
    /// 執行紀錄是否讀完。沒讀完時，找不到成功紀錄不代表沒有成功過。
    pub history_complete: bool,
    /// 各裝置結果是否讀到。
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
        hyper_backup && active_backup
    }
}

/// 讀取兩個套件。其中一個失敗不影響另一個。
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
    Report {
        hyper_backup,
        active_backup,
    }
}

fn section<T>(result: Result<T>) -> Section<T> {
    match result {
        Ok(value) => Section::Read(value),
        Err(error) => Section::Failed(error.to_string()),
    }
}

/// 取出必要的清單欄位。欄位不見代表 API 改版，不能當成「沒有工作」。
fn take_list(data: &mut Value, key: &str) -> Result<Vec<Value>> {
    match data[key].take() {
        Value::Array(items) => Ok(items),
        _ => Err(Error::Other(format!(
            "回應缺少 {key}，DSM 的 API 可能已改版"
        ))),
    }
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
        // 較舊的版本可能不接受新欄位。
        Err(Error::Api { .. }) => query(HB_FIELDS_BASIC.to_vec()).await,
        other => other,
    }
}

/// 依 state、status、last_bkp_result 的順序判讀，與 Hyper Backup 介面相同。
pub fn hyper_backup_label(status: &Value) -> &'static str {
    match status["state"].as_str() {
        Some("backupable") => {}
        Some("error_detect") => return "檢查備份完整性中",
        Some("unauth") => return "異常（目的地未授權）",
        Some("endofservice") => return "異常（服務已終止）",
        Some("broken") => return "異常（目的地損毀）",
        Some("restore_only") => return "異常（僅能還原）",
        _ => return "未知",
    }
    if !matches!(status["status"].as_str(), None | Some("" | "none")) {
        return "執行中";
    }
    if status["is_modified"] == true {
        return "未知（設定已變更）";
    }
    match status["last_bkp_result"].as_str() {
        Some("done" | "success") => "成功",
        Some("partial") => "部分成功",
        Some("failed") => "失敗",
        Some("cksum_failed") => "失敗（校驗錯誤）",
        Some("dest_missing") => "失敗（找不到目的地）",
        Some("version_delete_failed") => "失敗（刪除版本失敗）",
        Some("cancel") => "已取消",
        Some("suspend") => "已暫停",
        Some("none") => "從未執行",
        Some("backingup" | "resuming") => "執行中",
        _ => "未知",
    }
}

pub fn abb_label(result: &Value) -> &'static str {
    match result["status"].as_i64() {
        Some(ABB_SUCCESS) => "成功",
        Some(3) => "部分成功",
        Some(4) => "失敗",
        Some(5) => "已取消",
        Some(6) => "沒有備份",
        _ => "未知",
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

/// 回傳（期間內的執行紀錄, 是否讀完）。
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
                warnings.push("執行紀錄沒有讀完，上次成功時間可能不準".into());
            }
            (rows, complete)
        }
        Err(error) => {
            warnings.push(format!("讀不到執行紀錄：{error}"));
            (Vec::new(), false)
        }
    };
    let transfers = abb_transfers(client, since, now).await;
    if let Err(error) = &transfers {
        warnings.push(format!("讀不到各裝置結果：{error}"));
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
            .filter(|row| row["result_id"].is_i64())
            .or_else(|| newest(runs.iter().copied()));
        let run_ids: HashSet<i64> = runs
            .iter()
            .copied()
            .chain(&last_result)
            .filter_map(|row| row["result_id"].as_i64())
            .collect();

        let mut devices = Vec::new();
        for device in task["devices"].as_array().into_iter().flatten() {
            // 同一台裝置可能屬於多個工作，只取這個工作的紀錄。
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
                    let name = task["task_name"].as_str().unwrap_or("未命名");
                    warnings.push(format!("{name}：讀不到錯誤明細：{error}"));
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
    fn hyper_backup_labels() {
        let label = |state: &str, status: &str, result: &str| {
            hyper_backup_label(
                &json!({"state": state, "status": status, "last_bkp_result": result}),
            )
        };
        assert_eq!(label("backupable", "none", "done"), "成功");
        assert_eq!(label("backupable", "none", "partial"), "部分成功");
        assert_eq!(label("backupable", "backup", "done"), "執行中");
        assert_eq!(label("backupable", "none", "brand_new"), "未知");
        assert_eq!(label("brand_new", "none", "done"), "未知");
        assert_eq!(label("restore_only", "none", "done"), "異常（僅能還原）");
        assert_eq!(
            hyper_backup_label(&json!({"state": "backupable", "status": "none",
            "last_bkp_result": "done", "is_modified": true})),
            "未知（設定已變更）"
        );
    }
}

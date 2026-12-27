//! Turns what was last read from a NAS into the rows the dashboard shows.

use chrono::{Local, NaiveDateTime, TimeZone};
use serde::Serialize;
use serde_json::Value;

use crate::backup::{
    AbbTask, ActiveBackup, HyperBackupTask, Outcome, abb_outcome, hyper_backup_outcome,
};
use crate::config::Config;
use crate::connections::Connection;
use crate::redact::redact;

/// Worst first; the dashboard sorts by this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    Failed,
    /// The NAS or package could not be read, so the last known state proves nothing.
    Stale,
    Overdue,
    Partial,
    Warning,
    Unknown,
    Running,
    Ok,
}

#[derive(Debug, Serialize)]
pub struct Task {
    pub id: String,
    pub nas_id: u64,
    pub company: String,
    pub location: String,
    pub source: &'static str,
    pub name: String,
    pub kind: Option<&'static str>,
    pub health: Health,
    pub outcome: Outcome,
    pub raw_code: String,
    pub overdue: bool,
    pub overdue_limit_hours: u32,
    pub scheduled: bool,
    /// Epoch seconds, like every time here.
    pub last_success: Option<i64>,
    /// False when a missing `last_success` does not mean there was none.
    pub last_success_known: bool,
    pub last_run: Option<i64>,
    pub next_run: Option<i64>,
    pub devices: Vec<Device>,
    pub messages: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Device {
    pub name: String,
    pub outcome: Option<Outcome>,
    pub raw_code: Option<i64>,
    pub last_success: Option<i64>,
}

/// Facts about a task, before deciding its health.
struct Facts {
    source: &'static str,
    id: String,
    name: String,
    kind: Option<&'static str>,
    outcome: Outcome,
    raw_code: String,
    last_success: Option<i64>,
    last_success_known: bool,
    last_run: Option<i64>,
    next_run: Option<i64>,
    devices: Vec<Device>,
    messages: Vec<String>,
}

/// Where the tasks come from and how to judge them.
pub struct Context<'a> {
    pub config: &'a Config,
    pub connection: &'a Connection,
    pub stale: bool,
    pub now: i64,
}

pub fn hyper_backup_tasks(context: &Context, tasks: &[HyperBackupTask]) -> Vec<Task> {
    tasks
        .iter()
        .map(|task| build(context, hyper_backup_facts(task)))
        .collect()
}

pub fn active_backup_tasks(context: &Context, abb: &ActiveBackup) -> Vec<Task> {
    abb.tasks
        .iter()
        .map(|task| build(context, abb_facts(task, abb.history_complete)))
        .collect()
}

fn build(context: &Context, facts: Facts) -> Task {
    let Context {
        config,
        connection,
        stale,
        now,
    } = *context;
    let scheduled = facts.next_run.is_some();
    let limit = config.overdue_limit(&facts.name, scheduled);
    let overdue = match facts.last_success {
        Some(time) => now - time > i64::from(limit) * 3600,
        None => facts.last_success_known,
    };
    let mut health = match facts.outcome {
        Outcome::Success => Health::Ok,
        Outcome::Partial => Health::Partial,
        Outcome::Failed | Outcome::DestinationError => Health::Failed,
        Outcome::Canceled | Outcome::Suspended | Outcome::NoBackup => Health::Warning,
        Outcome::Running | Outcome::Checking => Health::Running,
        Outcome::NeverRun | Outcome::Unknown => Health::Unknown,
    };
    if facts
        .devices
        .iter()
        .any(|d| d.outcome == Some(Outcome::Failed))
    {
        health = health.min(Health::Partial);
    }
    if facts.last_success.is_none() {
        health = health.min(Health::Unknown);
    }
    if overdue {
        health = health.min(Health::Overdue);
    }
    if stale {
        health = Health::Stale;
    }
    Task {
        id: format!("{}/{}/{}", connection.id, facts.source, facts.id),
        nas_id: connection.id,
        company: connection.company.clone(),
        location: connection.location.clone(),
        source: facts.source,
        name: facts.name,
        kind: facts.kind,
        health,
        outcome: facts.outcome,
        raw_code: facts.raw_code,
        overdue,
        overdue_limit_hours: limit,
        scheduled,
        last_success: facts.last_success,
        last_success_known: facts.last_success_known,
        last_run: facts.last_run,
        next_run: facts.next_run,
        devices: facts.devices,
        messages: facts.messages,
    }
}

fn hyper_backup_facts(entry: &HyperBackupTask) -> Facts {
    let mut facts = Facts {
        source: "hyper_backup",
        id: text(&entry.task["task_id"]),
        name: text(&entry.task["name"]),
        kind: None,
        outcome: Outcome::Unknown,
        raw_code: String::new(),
        last_success: None,
        last_success_known: false,
        last_run: None,
        next_run: None,
        devices: Vec::new(),
        messages: Vec::new(),
    };
    let status = match &entry.status {
        Ok(status) => status,
        Err(error) => {
            facts.messages.push(error.clone());
            return facts;
        }
    };
    facts.outcome = hyper_backup_outcome(status);
    facts.raw_code = ["state", "status", "last_bkp_result"]
        .map(|key| text(&status[key]))
        .join(" / ");
    facts.last_run = nas_time(&status["last_bkp_end_time"]).or(nas_time(&status["last_bkp_time"]));
    facts.next_run = nas_time(&status["next_bkp_time"]);
    facts.last_success = nas_time(&status["last_bkp_success_time"]);
    if facts.last_success.is_none() && facts.outcome == Outcome::Success {
        // Older versions do not report the time of the last success.
        facts.last_success = facts.last_run;
    }
    facts.last_success_known = facts.last_success.is_some() || facts.outcome == Outcome::NeverRun;
    let error = text(&status["last_bkp_error"]);
    if !error.is_empty() && facts.outcome != Outcome::Success {
        facts.messages.push(error);
    }
    facts
}

fn abb_facts(entry: &AbbTask, history_complete: bool) -> Facts {
    let last = entry.last_result.as_ref();
    let outcome = last.map_or(Outcome::NeverRun, abb_outcome);
    let last_run = last.and_then(|row| epoch(&row["time_end"]));
    // The newest run is known even when the history could not be read.
    let last_success = entry
        .last_success
        .as_ref()
        .and_then(|row| epoch(&row["time_end"]))
        .max(last_run.filter(|_| outcome == Outcome::Success));
    let devices = entry.devices.iter().map(|item| Device {
        name: text(&item.device["host_name"]),
        outcome: item.last.as_ref().map(abb_outcome),
        raw_code: item.last.as_ref().and_then(|row| row["status"].as_i64()),
        last_success: item
            .last_success
            .as_ref()
            .and_then(|row| epoch(&row["time_end"])),
    });
    let problems = entry
        .details
        .iter()
        .filter(|row| row["log_level"] == 0 || row["log_level"] == 1);
    Facts {
        source: "active_backup",
        id: text(&entry.task["task_id"]),
        name: text(&entry.task["task_name"]),
        kind: match entry.task["backup_type"].as_i64() {
            Some(1) => Some("vm"),
            Some(2) => Some("pc"),
            Some(3) => Some("physical_server"),
            Some(4) => Some("file_server"),
            Some(5) => Some("nas"),
            _ => None,
        },
        outcome,
        raw_code: last.map(|row| text(&row["status"])).unwrap_or_default(),
        last_success,
        last_success_known: last_success.is_some() || history_complete,
        last_run,
        next_run: epoch(&entry.task["next_trigger_time"]),
        devices: devices.collect(),
        messages: problems.take(20).map(message).collect(),
    }
}

/// DSM gives numeric log types without text, so the numbers are shown as they are.
fn message(row: &Value) -> String {
    let mut params = row["other_params"].clone();
    redact(&mut params);
    format!(
        "log_type={} error_code={} {params}",
        row["log_type"], row["error_code"]
    )
}

fn epoch(value: &Value) -> Option<i64> {
    value.as_i64().filter(|time| *time > 0)
}

/// Hyper Backup gives NAS local time without a zone; it is read in this computer's zone.
fn nas_time(value: &Value) -> Option<i64> {
    let text = value.as_str()?.trim().replace('-', "/");
    ["%Y/%m/%d %H:%M:%S", "%Y/%m/%d %H:%M"]
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(&text, format).ok())
        .and_then(|time| Local.from_local_datetime(&time).earliest())
        .map(|time| time.timestamp())
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::AbbDevice;
    use crate::connections::tests::connection;
    use serde_json::json;

    const NOW: i64 = 1_798_300_000;
    const HOUR: i64 = 3600;

    fn abb_tasks(abb: &ActiveBackup, stale: bool) -> Vec<Task> {
        let context = Context {
            config: &Config::default(),
            connection: &connection(),
            stale,
            now: NOW,
        };
        active_backup_tasks(&context, abb)
    }

    fn run(status: i64, hours_ago: i64) -> Value {
        json!({"status": status, "time_end": NOW - hours_ago * HOUR})
    }

    fn abb(last: Value, success: Option<Value>, next: i64, history_complete: bool) -> ActiveBackup {
        let task =
            json!({"task_id": 1, "task_name": "T", "backup_type": 2, "next_trigger_time": next});
        ActiveBackup {
            tasks: vec![AbbTask {
                task,
                last_result: Some(last),
                last_success: success,
                devices: Vec::new(),
                details: Vec::new(),
            }],
            warnings: Vec::new(),
            history_complete,
            devices_read: true,
        }
    }

    fn health(abb: &ActiveBackup) -> Health {
        abb_tasks(abb, false)[0].health
    }

    #[test]
    fn recent_success_is_ok_and_old_success_is_overdue() {
        assert_eq!(health(&abb(run(2, 71), None, NOW, true)), Health::Ok);
        assert_eq!(health(&abb(run(2, 73), None, NOW, true)), Health::Overdue);
    }

    #[test]
    fn tasks_without_a_schedule_get_the_longer_limit() {
        assert_eq!(health(&abb(run(2, 100), None, 0, true)), Health::Ok);
        assert_eq!(health(&abb(run(2, 169), None, 0, true)), Health::Overdue);
    }

    #[test]
    fn partial_is_not_ok_and_failure_beats_overdue() {
        assert_eq!(
            health(&abb(run(3, 1), Some(run(2, 24)), NOW, true)),
            Health::Partial
        );
        let failed = abb(run(4, 1), Some(run(2, 500)), NOW, true);
        let task = &abb_tasks(&failed, false)[0];
        assert_eq!((task.health, task.overdue), (Health::Failed, true));
    }

    #[test]
    fn missing_success_is_overdue_only_when_history_was_read() {
        assert_eq!(health(&abb(run(5, 1), None, NOW, true)), Health::Overdue);
        assert_eq!(health(&abb(run(5, 1), None, NOW, false)), Health::Warning);
    }

    #[test]
    fn unseen_codes_are_never_ok() {
        assert_eq!(
            health(&abb(run(77, 1), Some(run(2, 5)), NOW, true)),
            Health::Unknown
        );
    }

    #[test]
    fn a_failed_device_is_visible_even_if_the_task_succeeded() {
        let mut data = abb(run(2, 1), None, NOW, true);
        data.tasks[0].devices.push(AbbDevice {
            device: json!({"host_name": "PC"}),
            last: Some(run(4, 1)),
            last_success: None,
        });
        assert_eq!(health(&data), Health::Partial);
    }

    #[test]
    fn stale_data_never_stays_green() {
        let data = abb(run(2, 1), None, NOW, true);
        assert_eq!(abb_tasks(&data, true)[0].health, Health::Stale);
    }

    #[test]
    fn hyper_backup_times() {
        let time = |hours_ago: i64| {
            let time = Local.timestamp_opt(NOW - hours_ago * HOUR, 0).unwrap();
            time.format("%Y/%m/%d %H:%M:%S").to_string()
        };
        let health = |status: Value| {
            let task = HyperBackupTask {
                task: json!({"task_id": 1, "name": "T"}),
                status: Ok(status),
            };
            {
                let context = Context {
                    config: &Config::default(),
                    connection: &connection(),
                    stale: false,
                    now: NOW,
                };
                hyper_backup_tasks(&context, &[task])[0].health
            }
        };
        let status = |success: &str| {
            json!({"state": "backupable", "status": "none", "last_bkp_result": "done",
                   "last_bkp_success_time": success, "next_bkp_time": time(-5)})
        };
        assert_eq!(health(status(&time(10))), Health::Ok);
        assert_eq!(health(status(&time(80))), Health::Overdue);
        assert_eq!(health(status("some new format")), Health::Unknown);
    }
}

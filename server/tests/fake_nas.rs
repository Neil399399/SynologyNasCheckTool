//! Fake DSM built from community-documented responses, to test the reading flow.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Form, State};
use axum::{Json, Router, routing::post};
use serde_json::{Value, json};
use synology_nas_check::backup::{self, Outcome, Report, Section, hyper_backup_outcome};
use synology_nas_check::dsm::DsmClient;
use synology_nas_check::hardware::{self, Level};

const NOW: i64 = 1_798_300_000;
const DAY: i64 = 86400;

#[derive(Clone)]
struct Nas {
    apis: Vec<&'static str>,
    errors: HashMap<(&'static str, &'static str), i64>,
    reject_new_fields: bool,
    results: Vec<Value>,
    calls: Arc<Mutex<Vec<String>>>,
}

fn run(result_id: i64, status: i64, age_days: i64) -> Value {
    json!({"result_id": result_id, "task_id": 5, "status": status, "job_action": 1,
           "time_start": NOW - age_days * DAY - 60, "time_end": NOW - age_days * DAY})
}

impl Default for Nas {
    fn default() -> Self {
        // A successful version deletion (131072) must not count as a successful backup.
        let mut delete_version = run(12, 2, 0);
        delete_version["job_action"] = json!(131072);
        Self {
            apis: vec![
                "SYNO.API.Auth",
                "SYNO.Backup.Task",
                "SYNO.ActiveBackup.Task",
                "SYNO.ActiveBackup.Log",
                "SYNO.ActiveBackup.Overview",
                "SYNO.Storage.CGI.Storage",
                "SYNO.DSM.Info",
                "SYNO.Core.System.Utilization",
                "SYNO.Core.Hardware.PowerSchedule",
            ],
            errors: HashMap::new(),
            reject_new_fields: false,
            results: vec![run(11, 3, 1), run(10, 2, 2), delete_version],
            calls: Arc::default(),
        }
    }
}

fn fail(code: i64) -> Json<Value> {
    Json(json!({"success": false, "error": {"code": code}}))
}

async fn reply(State(nas): State<Nas>, Form(form): Form<HashMap<String, String>>) -> Json<Value> {
    let (api, method) = (form["api"].as_str(), form["method"].as_str());
    nas.calls.lock().unwrap().push(format!("{api} {method}"));
    if let Some(code) = nas.errors.get(&(api, method)) {
        return fail(*code);
    }
    let public = matches!(method, "query" | "login" | "logout");
    if !public && form.get("_sid").map(String::as_str) != Some("SID") {
        return fail(119);
    }
    let data = match (api, method) {
        (_, "query") => nas
            .apis
            .iter()
            .map(|name| {
                (
                    name.to_string(),
                    json!({"path": "entry.cgi", "minVersion": 1, "maxVersion": 7}),
                )
            })
            .collect(),
        (_, "login") if form["passwd"] != "right&pass" => return fail(400),
        (_, "login") => json!({"sid": "SID", "synotoken": "TOKEN"}),
        (_, "logout") => json!({}),
        ("SYNO.Backup.Task", "list") => {
            json!({"task_list": [{"task_id": 1, "name": "Daily backup"}]})
        }
        ("SYNO.Backup.Task", "status") => {
            if nas.reject_new_fields && form["additional"].contains("last_bkp_success_time") {
                return fail(120);
            }
            json!({"state": "backupable", "status": "none", "last_bkp_result": "done"})
        }
        ("SYNO.ActiveBackup.Task", "list") => json!({"tasks": [{
            "task_id": 5, "task_name": "Office PCs", "backup_type": 2, "last_result": nas.results[0],
            "devices": [{"device_id": 1, "host_name": "PC-A"}, {"device_id": 2, "host_name": "PC-B"}]}]}),
        (_, "list_result") => {
            let (offset, limit): (usize, usize) = (
                form["offset"].parse().unwrap(),
                form["limit"].parse().unwrap(),
            );
            let page: Vec<_> = nas.results.iter().skip(offset).take(limit).collect();
            json!({"results": page})
        }
        (_, "list_result_detail") => json!({"result_detail_list": [{"log_level": 0}]}),
        (_, "list_device_transfer_size") => json!({"device_list": [
            {"device": {"device_id": 1}, "transfer_list": [run(10, 2, 2), run(11, 2, 1)]},
            // 99 belongs to another task and must not be counted.
            {"device": {"device_id": 2}, "transfer_list": [run(10, 2, 2), run(11, 4, 1), run(99, 2, 0)]}]}),
        (_, "load_info") => json!({
            "disks": [{"id": "sda", "serial": "SECRET", "status": "normal"}],
            "storagePools": [], "volumes": [{"id": "volume_1", "status": "normal"}]}),
        (_, "getinfo") => json!({"model": "DS918+", "serial": "SECRET", "temperature": 40}),
        (_, "get") => json!({"cpu": {"user_load": 4, "system_load": 2, "other_load": 3},
            "memory": {"real_usage": 24}}),
        ("SYNO.Core.Hardware.PowerSchedule", "load") => json!({"poweroff_tasks": [],
            "poweron_tasks": [{"enabled": true, "hour": 7, "min": 30, "weekdays": "1,2,3,4,5"}]}),
        _ => return fail(103),
    };
    Json(json!({"success": true, "data": data}))
}

async fn start(nas: Nas) -> DsmClient {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new()
        .route("/webapi/{file}", post(reply))
        .with_state(nas);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    DsmClient::for_test(url).unwrap()
}

async fn read(nas: Nas) -> Report {
    let mut client = start(nas).await;
    client.login("viewer", "right&pass", None).await.unwrap();
    let report = backup::read(&client, NOW, 90).await;
    client.logout().await.unwrap();
    report
}

fn abb(report: &Report) -> &backup::ActiveBackup {
    match &report.active_backup {
        Section::Read(abb) => abb,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn reads_both_packages_and_logs_out() {
    let nas = Nas::default();
    let calls = nas.calls.clone();
    let report = read(nas).await;
    assert!(report.is_complete());
    let Section::Read(tasks) = &report.hyper_backup else {
        panic!()
    };
    assert_eq!(
        hyper_backup_outcome(tasks[0].status.as_ref().unwrap()),
        Outcome::Success
    );
    assert_eq!(
        calls.lock().unwrap().last().unwrap(),
        "SYNO.API.Auth logout"
    );
}

#[tokio::test]
async fn partial_success_names_the_failed_device() {
    let report = read(Nas::default()).await;
    let task = &abb(&report).tasks[0];
    assert_eq!(task.last_result.as_ref().unwrap()["status"], 3);
    assert_eq!(task.last_success.as_ref().unwrap()["result_id"], 10);
    let statuses: Vec<_> = task
        .devices
        .iter()
        .map(|d| d.last.as_ref().unwrap()["status"].as_i64().unwrap())
        .collect();
    assert_eq!(statuses, [2, 4]);
}

#[tokio::test]
async fn reads_the_nas_itself_without_serial_numbers() {
    let mut nas = Nas::default();
    let report = read(nas.clone()).await;
    let Section::Read(hardware) = &report.hardware else {
        panic!("{:?}", report.hardware)
    };
    assert!(!serde_json::to_string(hardware).unwrap().contains("SECRET"));
    let details = hardware::details(hardware, 90);
    assert_eq!(details.level, Level::Ok);
    assert_eq!(details.cpu_percent, Some(9));
    assert_eq!(details.power_schedule.unwrap()[0].hour, 7);

    // CPU load and power schedule are optional, the storage state is not.
    nas.apis
        .retain(|name| *name != "SYNO.Core.Hardware.PowerSchedule");
    nas.errors
        .insert(("SYNO.Core.System.Utilization", "get"), 1055);
    assert!(read(nas.clone()).await.is_complete());
    nas.errors
        .insert(("SYNO.Storage.CGI.Storage", "load_info"), 105);
    let report = read(nas).await;
    assert!(matches!(report.hardware, Section::Failed(_)));
    assert_eq!(abb(&report).tasks.len(), 1);
}

#[tokio::test]
async fn reads_every_history_page() {
    let mut results = vec![run(11, 3, 1)];
    results.extend((0..200).map(|n| run(1000 + n, 4, 1)));
    results.push(run(10, 2, 2));
    let report = read(Nas {
        results,
        ..Nas::default()
    })
    .await;
    assert_eq!(
        abb(&report).tasks[0].last_success.as_ref().unwrap()["result_id"],
        10
    );
}

#[tokio::test]
async fn falls_back_when_new_fields_are_rejected() {
    let report = read(Nas {
        reject_new_fields: true,
        ..Nas::default()
    })
    .await;
    assert!(report.is_complete());
}

#[tokio::test]
async fn one_package_failing_does_not_hide_the_other() {
    let mut nas = Nas::default();
    nas.errors.insert(("SYNO.Backup.Task", "list"), 105);
    let report = read(nas).await;
    assert!(!report.is_complete());
    let Section::Failed(error) = &report.hyper_backup else {
        panic!()
    };
    assert!(error.contains("permission denied (code 105)"), "{error}");
    assert_eq!(abb(&report).tasks.len(), 1);
}

#[tokio::test]
async fn unreadable_history_is_not_treated_as_no_success() {
    let mut nas = Nas::default();
    nas.errors
        .insert(("SYNO.ActiveBackup.Log", "list_result"), 105);
    let report = read(nas).await;
    assert!(!report.is_complete());
    assert!(!abb(&report).history_complete);
}

#[tokio::test]
async fn missing_package_is_reported() {
    let mut nas = Nas::default();
    nas.apis.retain(|name| *name != "SYNO.ActiveBackup.Task");
    let report = read(nas).await;
    assert!(matches!(report.active_backup, Section::Missing));
    assert!(!report.is_complete());
}

#[tokio::test]
async fn wrong_password_is_tried_once() {
    let nas = Nas::default();
    let calls = nas.calls.clone();
    let mut client = start(nas).await;
    let error = client.login("viewer", "wrong", None).await.unwrap_err();
    assert!(
        error.to_string().contains("wrong account or password"),
        "{error}"
    );
    let logins = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.ends_with("login"))
        .count();
    assert_eq!(logins, 1);
}

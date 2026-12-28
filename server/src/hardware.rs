//! Reads and interprets the state of the NAS itself: disks, storage pools, volumes and system.
//!
//! These are internal DSM APIs. Only "normal" is confirmed by published responses, so a
//! code that is not recognized is never shown as healthy and always keeps its raw text.

use chrono::{DateTime, Datelike, TimeZone, Timelike};
use serde::Serialize;
use serde_json::{Value, json};

use crate::dsm::{DsmClient, Result};

const STORAGE: &str = "SYNO.Storage.CGI.Storage";

/// Raw responses.
#[derive(Debug, Serialize)]
pub struct Hardware {
    pub storage: Value,
    pub system: Option<Value>,
    /// CPU and memory at the moment of reading. DSM sometimes refuses this one.
    pub utilization: Option<Value>,
    /// Not every model has one, and it says nothing about the health of the NAS.
    pub power_schedule: Option<Value>,
    pub warnings: Vec<String>,
}

pub fn is_available(client: &DsmClient) -> bool {
    client.has(STORAGE)
}

pub async fn read(client: &DsmClient) -> Result<Hardware> {
    let mut storage = client.call(STORAGE, "load_info", json!({})).await?;
    // A missing list means the API changed; that is not "no disks".
    for key in ["disks", "storagePools", "volumes"] {
        crate::backup::require_list(&storage, key)?;
    }
    remove_serials(&mut storage);
    let mut warnings = Vec::new();
    let system = match client.call("SYNO.DSM.Info", "getinfo", json!({})).await {
        Ok(mut system) => {
            remove_serials(&mut system);
            Some(system)
        }
        Err(error) => {
            warnings.push(format!("cannot read system information: {error}"));
            None
        }
    };
    let utilization = client
        .call("SYNO.Core.System.Utilization", "get", json!({}))
        .await
        .ok();
    let power_schedule = client
        .call("SYNO.Core.Hardware.PowerSchedule", "load", json!({}))
        .await
        .ok();
    Ok(Hardware {
        storage,
        system,
        utilization,
        power_schedule,
        warnings,
    })
}

/// Serial numbers are not needed and should not end up in a shared probe file.
fn remove_serials(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("serial");
            map.values_mut().for_each(remove_serials);
        }
        Value::Array(items) => items.iter_mut().for_each(remove_serials),
        _ => {}
    }
}

/// Worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Critical,
    Warning,
    /// A code that is not recognized.
    Unknown,
    /// Healthy, with maintenance such as data scrubbing going on.
    Busy,
    Ok,
}

#[derive(Debug, Serialize)]
pub struct Details {
    pub level: Level,
    pub model: Option<String>,
    pub dsm_version: Option<String>,
    pub temperature: Option<i64>,
    pub temperature_warning: bool,
    pub uptime_seconds: Option<i64>,
    pub cpu_percent: Option<i64>,
    pub memory_percent: Option<i64>,
    /// Problems DSM reports for its own system partition.
    pub system_codes: Vec<String>,
    pub volumes: Vec<Space>,
    pub pools: Vec<Space>,
    pub disks: Vec<Disk>,
    /// `None` if it could not be read, which is not the same as no schedule.
    pub power_schedule: Option<Vec<PowerTask>>,
}

/// Turns the NAS on or off at a time of its own clock.
#[derive(Debug, PartialEq, Serialize)]
pub struct PowerTask {
    pub on: bool,
    pub enabled: bool,
    pub hour: i64,
    pub minute: i64,
    /// 0 is Sunday.
    pub weekdays: Vec<i64>,
}

/// A volume or a storage pool.
#[derive(Debug, Serialize)]
pub struct Space {
    pub id: String,
    /// The number DSM shows, as in "Volume 1".
    pub number: Option<i64>,
    pub level: Level,
    pub codes: Vec<String>,
    /// Raw RAID type, such as "raid_5".
    pub raid: Option<String>,
    pub total: Option<u64>,
    pub used: Option<u64>,
    /// Usage reached the configured limit.
    pub full: bool,
}

#[derive(Debug, Serialize)]
pub struct Disk {
    pub id: String,
    pub name: String,
    pub model: String,
    pub ssd: bool,
    pub size: Option<u64>,
    pub temperature: Option<i64>,
    /// Percent, only reported for some SSDs.
    pub remaining_life: Option<i64>,
    pub level: Level,
    pub codes: Vec<String>,
    pub too_many_bad_sectors: bool,
    pub life_too_low: bool,
}

pub fn details(hardware: &Hardware, volume_full_percent: u32) -> Details {
    let Hardware {
        storage,
        system,
        utilization,
        power_schedule,
        ..
    } = hardware;
    let system = system.as_ref().unwrap_or(&Value::Null);
    let utilization = utilization.as_ref().unwrap_or(&Value::Null);

    let disks: Vec<Disk> = items(storage, "disks").map(disk).collect();
    let pools: Vec<Space> = items(storage, "storagePools")
        .map(|pool| space(pool, None))
        .collect();
    let volumes: Vec<Space> = items(storage, "volumes")
        .map(|volume| space(volume, Some(volume_full_percent)))
        .collect();
    let system_codes: Vec<String> = ["system_crashed", "system_need_repair"]
        .into_iter()
        .filter(|key| storage["env"]["status"][key] == true)
        .map(Into::into)
        .collect();
    let temperature_warning = system["temperature_warn"] == true;

    let level = disks
        .iter()
        .map(|disk| disk.level)
        .chain(pools.iter().chain(&volumes).map(|space| space.level))
        .chain((!system_codes.is_empty()).then_some(Level::Critical))
        .chain(temperature_warning.then_some(Level::Warning))
        // A NAS always has disks; an empty list is not a healthy one.
        .chain(disks.is_empty().then_some(Level::Unknown))
        .min()
        .unwrap_or(Level::Unknown);
    Details {
        level,
        model: text(&system["model"]),
        dsm_version: text(&system["version_string"]),
        temperature: positive(&system["temperature"]),
        temperature_warning,
        uptime_seconds: positive(&system["uptime"]),
        cpu_percent: cpu(&utilization["cpu"]),
        memory_percent: number(&utilization["memory"]["real_usage"]),
        system_codes,
        volumes,
        pools,
        disks,
        power_schedule: power_schedule.as_ref().and_then(power_tasks),
    }
}

/// Anything unexpected makes the whole schedule unknown, so that no task is left out.
fn power_tasks(schedule: &Value) -> Option<Vec<PowerTask>> {
    let mut tasks = Vec::new();
    for (key, on) in [("poweron_tasks", true), ("poweroff_tasks", false)] {
        for task in schedule[key].as_array()? {
            let weekdays = task["weekdays"].as_str()?.split(',');
            let mut weekdays = weekdays
                .map(|day| day.trim().parse().ok().filter(|day| (0..7).contains(day)))
                .collect::<Option<Vec<i64>>>()?;
            weekdays.sort_unstable();
            weekdays.dedup();
            tasks.push(PowerTask {
                on,
                enabled: task["enabled"].as_bool()?,
                hour: number(&task["hour"]).filter(|hour| (0..24).contains(hour))?,
                minute: number(&task["min"]).filter(|minute| (0..60).contains(minute))?,
                weekdays,
            });
        }
    }
    Some(tasks)
}

/// Minutes a NAS may take to shut down or to start.
const SHUTDOWN_MINUTES: i64 = 10;
const START_MINUTES: i64 = 15;

/// Whether the schedule explains why the NAS does not answer. `last_answer` is when it
/// last did: a NAS that was still up after its shutdown time is not off because of it.
/// Assumes the clock of the NAS is in the time zone of `now`.
pub fn scheduled_off<Tz: TimeZone>(
    hardware: &Hardware,
    now: &DateTime<Tz>,
    last_answer: i64,
) -> bool {
    const WEEK: i64 = 7 * 24 * 60;
    let tasks = hardware.power_schedule.as_ref().and_then(power_tasks);
    let minute_of_week = |day: i64, hour: i64, minute: i64| (day * 24 + hour) * 60 + minute;
    let this_minute = minute_of_week(
        now.weekday().num_days_from_sunday().into(),
        now.hour().into(),
        now.minute().into(),
    );
    // How many minutes ago each task last took effect, and whether it was a shutdown.
    let last = tasks
        .iter()
        .flatten()
        .filter(|task| task.enabled)
        .flat_map(|task| {
            let delay = if task.on { START_MINUTES } else { 0 };
            task.weekdays.iter().map(move |day| {
                let time = minute_of_week(*day, task.hour, task.minute) + delay;
                ((this_minute - time).rem_euclid(WEEK), task.on)
            })
        })
        .min();
    last.is_some_and(|(minutes_ago, on)| {
        let shutdown = now.timestamp() - minutes_ago * 60;
        !on && last_answer <= shutdown + SHUTDOWN_MINUTES * 60
    })
}

fn items<'a>(storage: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    storage[key].as_array().into_iter().flatten()
}

fn disk(disk: &Value) -> Disk {
    // DSM versions differ in which of these they fill in.
    let (mut level, codes) = judge(disk, &["status", "overview_status", "smart_status"]);
    let too_many_bad_sectors = disk["exceed_bad_sector_thr"] == true;
    let life_too_low = disk["below_remain_life_thr"] == true;
    if too_many_bad_sectors || life_too_low {
        level = level.min(Level::Warning);
    }
    let life = &disk["remain_life"];
    let id = text(&disk["id"]).unwrap_or_default();
    Disk {
        name: text(&disk["longName"])
            .or_else(|| text(&disk["name"]))
            .unwrap_or_else(|| id.clone()),
        id,
        model: [&disk["vendor"], &disk["model"]]
            .into_iter()
            .filter_map(text)
            .collect::<Vec<_>>()
            .join(" "),
        ssd: disk["isSsd"] == true,
        size: size(&disk["size_total"]),
        temperature: positive(&disk["temp"]),
        // -1 means unknown.
        remaining_life: number(life)
            .or_else(|| number(&life["value"]))
            .filter(|life| *life >= 0),
        level,
        codes,
        too_many_bad_sectors,
        life_too_low,
    }
}

fn space(space: &Value, full_percent: Option<u32>) -> Space {
    let (mut level, codes) = judge(space, &["status"]);
    let (total, used) = (size(&space["size"]["total"]), size(&space["size"]["used"]));
    let full = match (full_percent, total, used) {
        (Some(limit), Some(total), Some(used)) if total > 0 => {
            u128::from(used) * 100 >= u128::from(total) * u128::from(limit)
        }
        _ => false,
    };
    if full {
        level = level.min(Level::Warning);
    }
    Space {
        id: text(&space["id"]).unwrap_or_default(),
        number: number(&space["num_id"]),
        level,
        codes,
        raid: text(&space["device_type"]),
        total,
        used,
        full,
    }
}

/// The worst level of the given fields, and every raw code that is not plainly normal.
fn judge(item: &Value, fields: &[&str]) -> (Level, Vec<String>) {
    let mut worst = None;
    let mut codes = Vec::new();
    for field in fields {
        let Some(code) = text(&item[field]) else {
            continue;
        };
        // Some disks have no S.M.A.R.T.; that says nothing about their health.
        if *field == "smart_status" && code.contains("support") {
            continue;
        }
        let level = level(&code);
        if code != "normal" {
            codes.push(format!("{field}={code}"));
        }
        worst = Some(worst.map_or(level, |worst: Level| worst.min(level)));
    }
    (worst.unwrap_or(Level::Unknown), codes)
}

fn level(code: &str) -> Level {
    let code = code.to_lowercase();
    let has = |parts: &[&str]| parts.iter().any(|part| code.contains(part));
    if matches!(code.as_str(), "normal" | "initialized" | "not_use") {
        Level::Ok
    } else if has(&["crash", "degrade", "fail", "critical", "read_only"]) {
        Level::Critical
    } else if has(&["warn", "attention", "repair", "rebuild"]) {
        // Protection is incomplete until a repair has finished.
        Level::Warning
    } else if has(&["background", "scrubbing", "expand", "migrat"]) {
        Level::Busy
    } else {
        Level::Unknown
    }
}

fn text(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn number(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str()?.trim().parse().ok())
}

/// Zero and negative values stand for "not available".
fn positive(value: &Value) -> Option<i64> {
    number(value).filter(|value| *value > 0)
}

/// DSM sends byte counts as strings.
fn size(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str()?.trim().parse().ok())
}

fn cpu(cpu: &Value) -> Option<i64> {
    let loads = ["user_load", "system_load", "other_load"].map(|key| number(&cpu[key]));
    let [Some(user), Some(system), Some(other)] = loads else {
        return None;
    };
    Some((user + system + other).min(100))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hardware(storage: Value) -> Hardware {
        Hardware {
            storage,
            system: None,
            utilization: None,
            power_schedule: None,
            warnings: Vec::new(),
        }
    }

    fn disk_with(changes: Value) -> Disk {
        let mut value = json!({"id": "sda", "name": "Drive 1", "status": "normal",
            "overview_status": "normal", "smart_status": "normal", "remain_life": -1,
            "vendor": "WDC     ", "model": "WD80EFAX-68KNBN0        ", "temp": 39,
            "size_total": "8001563222016", "exceed_bad_sector_thr": false});
        for (key, change) in changes.as_object().unwrap() {
            value[key] = change.clone();
        }
        disk(&value)
    }

    #[test]
    fn healthy_disk() {
        let disk = disk_with(json!({}));
        assert_eq!((disk.level, disk.codes.len()), (Level::Ok, 0));
        assert_eq!(disk.model, "WDC WD80EFAX-68KNBN0");
        assert_eq!(disk.size, Some(8_001_563_222_016));
        assert_eq!(disk.remaining_life, None);
    }

    #[test]
    fn any_bad_sign_makes_a_disk_abnormal() {
        for (changes, level) in [
            (json!({"status": "crashed"}), Level::Critical),
            (json!({"smart_status": "failing"}), Level::Critical),
            (json!({"overview_status": "warning"}), Level::Warning),
            (json!({"exceed_bad_sector_thr": true}), Level::Warning),
            (json!({"below_remain_life_thr": true}), Level::Warning),
            (json!({"status": "something_new"}), Level::Unknown),
            (json!({"smart_status": "not_support"}), Level::Ok),
        ] {
            assert_eq!(disk_with(changes.clone()).level, level, "{changes}");
        }
        // Without any status there is nothing to call healthy.
        assert_eq!(disk(&json!({"id": "sda"})).level, Level::Unknown);
    }

    #[test]
    fn space_levels() {
        let volume = |status: &str, used: &str| {
            let value = json!({"id": "volume_1", "num_id": 1, "status": status,
                "device_type": "raid_5", "size": {"total": "1000", "used": used}});
            space(&value, Some(90))
        };
        assert_eq!(volume("normal", "899").level, Level::Ok);
        assert!(volume("normal", "900").full);
        assert_eq!(volume("normal", "900").level, Level::Warning);
        assert_eq!(volume("degrade", "1").level, Level::Critical);
        assert_eq!(volume("background", "1").level, Level::Busy);
        assert_eq!(volume("degrade", "1").codes, ["status=degrade"]);
    }

    #[test]
    fn an_unclear_power_schedule_is_not_an_empty_one() {
        let task = json!({"enabled": true, "hour": 8, "min": 5, "weekdays": "1,0"});
        let schedule = json!({"poweron_tasks": [task], "poweroff_tasks": []});
        let expected = PowerTask {
            on: true,
            enabled: true,
            hour: 8,
            minute: 5,
            weekdays: vec![0, 1],
        };
        assert_eq!(power_tasks(&schedule), Some(vec![expected]));
        let none = json!({"poweron_tasks": [], "poweroff_tasks": []});
        assert_eq!(power_tasks(&none), Some(vec![]));
        assert_eq!(power_tasks(&json!({"poweron_tasks": []})), None);
        for (key, value) in [
            ("weekdays", json!("7")),
            ("hour", json!(24)),
            ("enabled", json!(1)),
        ] {
            let mut schedule = schedule.clone();
            schedule["poweron_tasks"][0][key] = value;
            assert_eq!(power_tasks(&schedule), None);
        }
    }

    #[test]
    fn the_schedule_explains_a_silent_nas() {
        let task = |hour: i64, weekdays: &str, enabled: bool| json!({"enabled": enabled, "hour": hour, "min": 0, "weekdays": weekdays});
        // 2026-12-28 is a Monday.
        let at = |day: u32, hour: u32, minute: u32| {
            let time = chrono::Utc.with_ymd_and_hms(2026, 12, day, hour, minute, 0);
            time.unwrap()
        };
        let mut nas = hardware(json!({}));
        let evening = at(28, 21, 50).timestamp();
        assert!(!scheduled_off(&nas, &at(28, 23, 0), evening));

        // On from 8 to 22 on working days.
        nas.power_schedule = Some(json!({
            "poweron_tasks": [task(8, "1,2,3,4,5", true)],
            "poweroff_tasks": [task(22, "1,2,3,4,5", true), task(12, "1", false)]}));
        let off = |now, last_answer| scheduled_off(&nas, &now, last_answer);
        assert!(!off(at(28, 21, 59), evening));
        assert!(off(at(28, 22, 0), evening));
        // The next morning it gets some time to start, then it counts as missing.
        assert!(off(at(29, 8, 14), evening));
        assert!(!off(at(29, 8, 15), evening));
        // A disabled shutdown explains nothing.
        assert!(!off(at(28, 13, 0), at(28, 11, 50).timestamp()));
        // Over the weekend, also when a new week begins.
        let friday = at(25, 21, 50).timestamp();
        assert!(off(at(27, 0, 0), friday) && off(at(28, 7, 0), friday));
        // Still answering during the shutdown, or turned on again by hand.
        assert!(off(at(28, 23, 0), at(28, 22, 5).timestamp()));
        assert!(!off(at(28, 23, 0), at(28, 22, 30).timestamp()));
    }

    #[test]
    fn the_worst_part_decides() {
        let mut storage = json!({"volumes": [], "storagePools": [{"status": "degrade"}],
            "disks": [{"status": "normal"}, {"status": "warning"}]});
        assert_eq!(
            details(&hardware(storage.clone()), 90).level,
            Level::Critical
        );
        storage["storagePools"] = json!([]);
        storage["disks"] = json!([]);
        assert_eq!(
            details(&hardware(storage.clone()), 90).level,
            Level::Unknown
        );
        storage["env"] = json!({"status": {"system_crashed": true}});
        assert_eq!(details(&hardware(storage), 90).level, Level::Critical);
    }
}

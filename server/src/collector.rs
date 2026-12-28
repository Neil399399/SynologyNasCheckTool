//! Reads every NAS on a schedule and keeps the latest result in memory.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use chrono::{Local, TimeZone, Utc};
use serde::Serialize;
use sqlx::postgres::PgPool;
use tokio::sync::Notify;
use tokio::task::AbortHandle;

use crate::backup::{self, ActiveBackup, HyperBackupTask, Report, Section};
use crate::config::Config;
use crate::connections::{self, Address, Connection, Input, Refusal, RowError, Store};
use crate::dsm::{Error, Result};
use crate::hardware::{self, Details, Hardware};
use crate::status::{self, Context, Task};

/// One read, including login and logout, may not take longer than this.
const READ_TIMEOUT: Duration = Duration::from_secs(300);

pub struct Collector {
    config: Config,
    store: Store,
    entries: Mutex<BTreeMap<u64, Arc<Entry>>>,
    /// Held while a change is checked and saved, so changes cannot overwrite each other.
    changes: tokio::sync::Mutex<()>,
}

/// One connection and what was last read through it. A changed connection gets a
/// new entry, so results of the old address never appear under the new one.
struct Entry {
    connection: Connection,
    state: Mutex<State>,
    refresh: Notify,
    task: OnceLock<AbortHandle>,
}

#[derive(Default)]
struct State {
    collecting: bool,
    checked_at: Option<i64>,
    /// When the NAS last answered.
    answered_at: Option<i64>,
    error: Option<String>,
    /// The NAS refused the login. Scheduled reads pause, so auto block is not triggered.
    login_rejected: bool,
    hyper_backup: Package<Vec<HyperBackupTask>>,
    active_backup: Package<ActiveBackup>,
    hardware: Package<Hardware>,
}

struct Package<T> {
    data: Option<T>,
    read_at: i64,
    error: Option<String>,
    missing: bool,
}

impl<T> Default for Package<T> {
    fn default() -> Self {
        Self {
            data: None,
            read_at: 0,
            error: None,
            missing: false,
        }
    }
}

impl<T> Package<T> {
    fn update(&mut self, section: Section<T>, now: i64) {
        self.missing = matches!(section, Section::Missing);
        self.error = None;
        match section {
            Section::Missing => self.data = None,
            // The old data stays, but is shown as stale.
            Section::Failed(error) => self.error = Some(error),
            Section::Read(data) => {
                self.data = Some(data);
                self.read_at = now;
            }
        }
    }

    fn view(&self, warnings: Vec<String>) -> PackageView {
        let state = match self {
            Self { missing: true, .. } => "not_installed",
            Self { error: Some(_), .. } => "failed",
            Self { data: Some(_), .. } => "read",
            _ => "pending",
        };
        PackageView {
            state,
            error: self.error.clone(),
            warnings,
        }
    }
}

#[derive(Serialize)]
pub struct Overview {
    pub generated_at: i64,
    pub interval_minutes: u32,
    /// Whether the person asking may change connections.
    pub can_edit: bool,
    pub nas: Vec<NasView>,
    pub tasks: Vec<Task>,
}

#[derive(Serialize)]
pub struct NasView {
    pub id: u64,
    pub company: String,
    pub location: String,
    pub address: Address,
    pub user: String,
    /// "ok", "partial", "unreachable", "powered_off" (by its own schedule) or "pending".
    pub state: &'static str,
    pub collecting: bool,
    pub login_rejected: bool,
    pub error: Option<String>,
    pub checked_at: Option<i64>,
    pub hyper_backup: PackageView,
    pub active_backup: PackageView,
    pub hardware: HardwareView,
}

#[derive(Serialize)]
pub struct HardwareView {
    #[serde(flatten)]
    pub package: PackageView,
    /// The details are old and may no longer be true.
    pub stale: bool,
    pub read_at: Option<i64>,
    pub details: Option<Details>,
}

#[derive(Serialize)]
pub struct PackageView {
    /// "read", "failed", "not_installed" or "pending".
    pub state: &'static str,
    pub error: Option<String>,
    pub warnings: Vec<String>,
}

impl Collector {
    /// Loads the saved connections and starts reading them.
    pub async fn start(config: Config, database_url: Option<&str>) -> Result<Arc<Self>> {
        let (store, saved) = Store::open(&config.data_dir, database_url).await?;
        let connections = match saved {
            Some(connections) => connections,
            None => {
                let imported = connections::import(&config.nas);
                if !imported.is_empty() {
                    store.save(&imported).await?;
                    tracing::info!("imported {} NAS from config.toml", imported.len());
                }
                imported
            }
        };
        if !config.nas.is_empty() {
            tracing::warn!(
                "[[nas]] in config.toml is no longer used; edit connections on the web page and set limits in [task_overdue_hours]"
            );
        }
        let collector = Arc::new(Self {
            config,
            store,
            entries: Mutex::default(),
            changes: tokio::sync::Mutex::default(),
        });
        for connection in connections {
            let entry = collector.watch(connection);
            collector.lock().insert(entry.connection.id, entry);
        }
        Ok(collector)
    }

    pub fn database(&self) -> Option<PgPool> {
        self.store.database().cloned()
    }

    pub fn refresh(&self) {
        for entry in self.lock().values() {
            if !entry.lock().collecting {
                entry.refresh.notify_one();
            }
        }
    }

    pub async fn add(self: &Arc<Self>, input: Input) -> std::result::Result<(), Refusal> {
        self.add_all(vec![input])
            .await
            .map_err(|refusal| match refusal {
                Refusal::Rows(rows) if rows.len() == 1 => Refusal::Invalid(rows[0].error),
                other => other,
            })
    }

    /// Adds all of them or, if any is refused, none.
    pub async fn add_all(self: &Arc<Self>, inputs: Vec<Input>) -> std::result::Result<(), Refusal> {
        let _changing = self.changes.lock().await;
        let current = self.connections();
        let first_id = current.last().map_or(1, |c| c.id + 1);
        let mut added: Vec<Connection> = Vec::new();
        let mut errors = Vec::new();
        for (row, input) in inputs.into_iter().enumerate() {
            let error = match Connection::from_input(input, first_id + row as u64, None) {
                Ok(connection) => {
                    if !is_used(&connection, current.iter().chain(&added)) {
                        added.push(connection);
                        continue;
                    }
                    "address_used"
                }
                Err(Refusal::Invalid(error)) => error,
                Err(other) => return Err(other),
            };
            errors.push(RowError { row, error });
        }
        if !errors.is_empty() {
            return Err(Refusal::Rows(errors));
        }
        self.put(current, added).await
    }

    pub async fn update(
        self: &Arc<Self>,
        id: u64,
        input: Input,
    ) -> std::result::Result<(), Refusal> {
        let _changing = self.changes.lock().await;
        let current = self.connections();
        let old = current.iter().find(|c| c.id == id);
        let connection = Connection::from_input(input, id, Some(old.ok_or(Refusal::NotFound)?))?;
        if is_used(&connection, current.iter()) {
            return Err(Refusal::Invalid("address_used"));
        }
        self.put(current, vec![connection]).await
    }

    pub async fn remove(&self, id: u64) -> std::result::Result<(), Refusal> {
        let _changing = self.changes.lock().await;
        let mut rest = self.connections();
        let count = rest.len();
        rest.retain(|c| c.id != id);
        if rest.len() == count {
            return Err(Refusal::NotFound);
        }
        self.save(&rest).await?;
        let removed = self.lock().remove(&id);
        if let Some(entry) = removed {
            entry.stop();
        }
        Ok(())
    }

    /// Adds or replaces connections. Saves first: a change that cannot be stored is
    /// not applied either.
    async fn put(
        self: &Arc<Self>,
        current: Vec<Connection>,
        changed: Vec<Connection>,
    ) -> std::result::Result<(), Refusal> {
        let mut all: BTreeMap<u64, Connection> = current.into_iter().map(|c| (c.id, c)).collect();
        all.extend(changed.iter().map(|c| (c.id, c.clone())));
        let all: Vec<_> = all.into_values().collect();
        self.save(&all).await?;
        let mut entries = self.lock();
        for connection in changed {
            let entry = self.watch(connection);
            if let Some(old) = entries.insert(entry.connection.id, entry) {
                old.stop();
            }
        }
        Ok(())
    }

    async fn save(&self, connections: &[Connection]) -> std::result::Result<(), Refusal> {
        self.store
            .save(connections)
            .await
            .map_err(|e| Refusal::Storage(e.to_string()))
    }

    /// Every NAS has its own background task, so a slow one does not delay the others.
    fn watch(self: &Arc<Self>, connection: Connection) -> Arc<Entry> {
        let entry = Arc::new(Entry {
            connection,
            state: Mutex::new(State {
                collecting: true,
                ..State::default()
            }),
            refresh: Notify::new(),
            task: OnceLock::new(),
        });
        let interval = Duration::from_secs(u64::from(self.config.interval_minutes) * 60);
        let task = tokio::spawn(run(Arc::clone(&entry), interval, self.config.history_days));
        let _ = entry.task.set(task.abort_handle());
        entry
    }

    pub fn overview(&self, now: i64, can_edit: bool) -> Overview {
        // Two missed reads mean the data is old, whatever the reason.
        let max_age =
            i64::from(self.config.interval_minutes) * 60 * 2 + READ_TIMEOUT.as_secs() as i64;
        let (mut views, mut tasks) = (Vec::new(), Vec::new());
        for entry in self.lock().values() {
            let state = entry.lock();
            tasks.extend(state.tasks(&self.config, &entry.connection, now, max_age));
            views.push(state.view(&self.config, &entry.connection, now, max_age));
        }
        tasks.sort_by(|a, b| {
            let key = |task: &Task| (task.health, task.last_success);
            key(a).cmp(&key(b)).then_with(|| a.id.cmp(&b.id))
        });
        views.sort_by(|a, b| (&a.company, &a.location, a.id).cmp(&(&b.company, &b.location, b.id)));
        Overview {
            generated_at: now,
            interval_minutes: self.config.interval_minutes,
            can_edit,
            nas: views,
            tasks,
        }
    }

    /// Sorted by id.
    fn connections(&self) -> Vec<Connection> {
        let entries = self.lock();
        entries.values().map(|e| e.connection.clone()).collect()
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<u64, Arc<Entry>>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Whether another connection already points to the same NAS.
fn is_used<'a>(connection: &Connection, mut others: impl Iterator<Item = &'a Connection>) -> bool {
    others.any(|other| other.id != connection.id && other.address.same_target(&connection.address))
}

async fn run(entry: Arc<Entry>, interval: Duration, history_days: u32) {
    let label = entry.connection.label();
    loop {
        entry.lock().collecting = true;
        let result = tokio::time::timeout(READ_TIMEOUT, read(&entry.connection, history_days))
            .await
            .unwrap_or_else(|_| Err(Error::Other("reading the NAS took too long".into())));
        if let Err(error) = &result {
            tracing::warn!("{label}: {error}");
        }
        let paused = {
            let mut state = entry.lock();
            state.apply(result, Utc::now().timestamp());
            state.login_rejected
        };
        tokio::select! {
            () = tokio::time::sleep(interval), if !paused => {}
            () = entry.refresh.notified() => {}
        }
    }
}

async fn read(connection: &Connection, history_days: u32) -> Result<Report> {
    let mut client = connection.open().await?;
    let report = backup::read(&client, Utc::now().timestamp(), history_days).await;
    if let Err(error) = client.logout().await {
        tracing::warn!("{}: {error}", connection.label());
    }
    Ok(report)
}

impl Entry {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn stop(&self) {
        if let Some(task) = self.task.get() {
            task.abort();
        }
    }
}

impl State {
    fn apply(&mut self, result: Result<Report>, now: i64) {
        self.collecting = false;
        self.checked_at = Some(now);
        self.login_rejected =
            matches!(&result, Err(Error::Api { method, .. }) if method == "login");
        // Any DSM error is an answer too.
        if matches!(&result, Ok(_) | Err(Error::Api { .. })) {
            self.answered_at = Some(now);
        }
        match result {
            Ok(report) => {
                self.error = None;
                self.hyper_backup.update(report.hyper_backup, now);
                self.active_backup.update(report.active_backup, now);
                self.hardware.update(report.hardware, now);
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    /// The NAS does not answer because its power schedule turned it off.
    fn powered_off(&self, now: i64) -> bool {
        let (Some(_), Some(hardware), Some(answered_at)) =
            (&self.error, &self.hardware.data, self.answered_at)
        else {
            return false;
        };
        let now = Local.timestamp_opt(now, 0).single();
        now.is_some_and(|now| hardware::scheduled_off(hardware, &now, answered_at))
    }

    fn is_stale<T>(&self, package: &Package<T>, now: i64, max_age: i64) -> bool {
        self.error.is_some() || package.error.is_some() || now - package.read_at > max_age
    }

    fn tasks(&self, config: &Config, connection: &Connection, now: i64, max_age: i64) -> Vec<Task> {
        // Nothing can have changed while the NAS is off. Overdue tasks still show.
        let off = self.powered_off(now);
        let context = |stale| Context {
            config,
            connection,
            stale,
            now,
        };
        let mut tasks = Vec::new();
        let package = &self.hyper_backup;
        if let Some(data) = &package.data {
            let context = context(match off {
                true => package.error.is_some(),
                false => self.is_stale(package, now, max_age),
            });
            tasks.extend(status::hyper_backup_tasks(&context, data));
        }
        let package = &self.active_backup;
        if let Some(data) = &package.data {
            let context = context(match off {
                true => package.error.is_some(),
                false => self.is_stale(package, now, max_age),
            });
            tasks.extend(status::active_backup_tasks(&context, data));
        }
        tasks
    }

    fn view(&self, config: &Config, connection: &Connection, now: i64, max_age: i64) -> NasView {
        let warnings = self.active_backup.data.as_ref();
        let warnings = warnings.map(|abb| abb.warnings.clone()).unwrap_or_default();
        let hyper_backup = self.hyper_backup.view(Vec::new());
        let active_backup = self.active_backup.view(warnings);
        let data = self.hardware.data.as_ref();
        let warnings = data.map(|hardware| hardware.warnings.clone());
        let hardware = HardwareView {
            package: self.hardware.view(warnings.unwrap_or_default()),
            stale: data.is_some() && self.is_stale(&self.hardware, now, max_age),
            read_at: data.map(|_| self.hardware.read_at),
            details: data.map(|data| hardware::details(data, config.volume_full_percent)),
        };
        let failed =
            |package: &PackageView| package.error.is_some() || !package.warnings.is_empty();
        let off = self.powered_off(now);
        let state = if off {
            "powered_off"
        } else if self.error.is_some() {
            "unreachable"
        } else if self.checked_at.is_none() {
            "pending"
        } else if failed(&hyper_backup) || failed(&active_backup) || failed(&hardware.package) {
            "partial"
        } else {
            "ok"
        };
        NasView {
            id: connection.id,
            company: connection.company.clone(),
            location: connection.location.clone(),
            address: connection.address.clone(),
            user: connection.user.clone(),
            state,
            collecting: self.collecting,
            login_rejected: self.login_rejected,
            error: self.error.clone().filter(|_| !off),
            checked_at: self.checked_at,
            hyper_backup,
            active_backup,
            hardware,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::tests::{connection, input, temp_dir};
    use crate::status::Health;
    use serde_json::json;

    const NOW: i64 = 1_798_300_000;

    fn report(hyper_backup: Section<Vec<HyperBackupTask>>) -> Report {
        Report {
            hyper_backup,
            active_backup: Section::Missing,
            hardware: Section::Missing,
        }
    }

    fn good() -> Report {
        // Unscheduled and just finished, so only staleness can make it abnormal.
        let time = chrono::DateTime::from_timestamp(NOW, 0).unwrap();
        let time = time
            .with_timezone(&chrono::Local)
            .format("%Y/%m/%d %H:%M:%S");
        report(Section::Read(vec![HyperBackupTask {
            task: json!({"task_id": 1, "name": "T"}),
            status: Ok(
                json!({"state": "backupable", "status": "none", "last_bkp_result": "done",
                              "last_bkp_success_time": time.to_string()}),
            ),
        }]))
    }

    fn health(state: &State, now: i64) -> Health {
        state.tasks(&Config::default(), &connection(), now, 3600)[0].health
    }

    fn view(state: &State, now: i64) -> NasView {
        state.view(&Config::default(), &connection(), now, 3600)
    }

    #[test]
    fn hardware_goes_stale_with_the_nas() {
        let mut state = State::default();
        assert!(!view(&state, NOW).hardware.stale);
        let mut good = good();
        good.hardware = Section::Read(Hardware {
            storage: json!({"disks": [{"status": "normal"}]}),
            system: None,
            utilization: None,
            power_schedule: None,
            warnings: Vec::new(),
        });
        state.apply(Ok(good), NOW);
        assert!(!view(&state, NOW).hardware.stale);
        state.apply(Err(Error::Unreachable("down".into())), NOW + 60);
        let hardware = view(&state, NOW + 60).hardware;
        assert!(hardware.stale && hardware.details.is_some());
    }

    #[test]
    fn a_scheduled_shutdown_is_not_a_lost_nas() {
        let mut state = State::default();
        let mut good = good();
        // Turned off at the minute of NOW, every day, and never on.
        let time = Local.timestamp_opt(NOW, 0).unwrap();
        let task = json!({"enabled": true, "weekdays": "0,1,2,3,4,5,6",
            "hour": chrono::Timelike::hour(&time), "min": chrono::Timelike::minute(&time)});
        good.hardware = Section::Read(Hardware {
            storage: json!({"disks": [{"status": "normal"}]}),
            system: None,
            utilization: None,
            power_schedule: Some(json!({"poweron_tasks": [], "poweroff_tasks": [task]})),
            warnings: Vec::new(),
        });
        state.apply(Ok(good), NOW - 600);
        assert_eq!(view(&state, NOW + 60).state, "ok");
        state.apply(Err(Error::Unreachable("down".into())), NOW + 60);
        let nas = view(&state, NOW + 7200);
        assert_eq!((nas.state, nas.error), ("powered_off", None));
        assert_eq!(health(&state, NOW + 7200), Health::Ok);

        // A NAS that refuses the login is not off.
        let refused = Error::Api {
            api: "A".into(),
            method: "login".into(),
            code: 400,
        };
        state.apply(Err(refused), NOW + 1800);
        assert_eq!(view(&state, NOW + 7200).state, "unreachable");
    }

    #[test]
    fn losing_the_nas_turns_old_results_stale() {
        let mut state = State::default();
        state.apply(Ok(good()), NOW);
        assert_eq!(health(&state, NOW), Health::Ok);
        state.apply(Err(Error::Unreachable("down".into())), NOW + 60);
        assert_eq!(health(&state, NOW + 60), Health::Stale);
        assert_eq!(view(&state, NOW).state, "unreachable");
        state.apply(Ok(good()), NOW + 120);
        assert_eq!(health(&state, NOW + 120), Health::Ok);
    }

    #[test]
    fn one_unreadable_package_turns_its_tasks_stale() {
        let mut state = State::default();
        state.apply(Ok(good()), NOW);
        state.apply(Ok(report(Section::Failed("permission".into()))), NOW + 60);
        assert_eq!(health(&state, NOW + 60), Health::Stale);
        assert_eq!(view(&state, NOW).state, "partial");
    }

    #[test]
    fn data_goes_stale_when_reads_stop() {
        let mut state = State::default();
        state.apply(Ok(good()), NOW);
        assert_eq!(health(&state, NOW + 3601), Health::Stale);
    }

    #[test]
    fn rejected_login_pauses_scheduled_reads() {
        let mut state = State::default();
        let error = |method: &str| Error::Api {
            api: "A".into(),
            method: method.into(),
            code: 400,
        };
        state.apply(Err(error("login")), NOW);
        assert!(state.login_rejected);
        state.apply(Err(error("query")), NOW);
        assert!(!state.login_rejected);
    }

    #[tokio::test]
    async fn connections_can_be_managed_and_survive_a_restart() {
        let dir = temp_dir("collector");
        let start = async || {
            let config = Config {
                data_dir: dir.clone(),
                ..Config::default()
            };
            Collector::start(config, None).await.unwrap()
        };
        // Port 1 on this computer, so nothing answers.
        let nas = |changes: serde_json::Value| {
            let mut all = json!({"address": "127.0.0.1", "port": 1});
            for (key, value) in changes.as_object().unwrap() {
                all[key] = value.clone();
            }
            input(all)
        };
        let collector = start().await;
        collector.add(nas(json!({}))).await.unwrap();
        let used = collector.add(nas(json!({"company": "Other"}))).await;
        assert_eq!(used, Err(Refusal::Invalid("address_used")));
        collector.add(nas(json!({"port": 2}))).await.unwrap();
        let rename = json!({"company": "New name", "password": ""});
        collector.update(1, nas(rename)).await.unwrap();
        collector.remove(2).await.unwrap();
        assert_eq!(collector.remove(2).await, Err(Refusal::NotFound));

        // One bad row, or the same address twice, and nothing is added.
        let batch = |ports: &[u16]| {
            ports
                .iter()
                .map(|port| nas(json!({"port": port})))
                .collect()
        };
        let row = |row, error| RowError { row, error };
        assert_eq!(
            collector.add_all(batch(&[3, 1, 4, 3])).await,
            Err(Refusal::Rows(vec![
                row(1, "address_used"),
                row(3, "address_used")
            ]))
        );
        assert_eq!(start().await.overview(NOW, true).nas.len(), 1);
        collector.add_all(batch(&[3, 4])).await.unwrap();
        assert_eq!(start().await.overview(NOW, true).nas.len(), 3);
        collector.remove(2).await.unwrap();
        collector.remove(3).await.unwrap();

        let view = start().await.overview(NOW, true);
        assert_eq!(view.nas.len(), 1);
        assert_eq!(view.nas[0].company, "New name");
        assert!(!serde_json::to_string(&view).unwrap().contains("p&ss"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

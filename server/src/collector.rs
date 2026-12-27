//! Reads every NAS on a schedule and keeps the latest result in memory.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::Utc;
use serde::Serialize;
use tokio::sync::Notify;

use crate::backup::{self, ActiveBackup, HyperBackupTask, Report, Section};
use crate::config::{Config, Nas};
use crate::dsm::{Error, Result};
use crate::status::{self, Task};

/// One read, including login and logout, may not take longer than this.
const READ_TIMEOUT: Duration = Duration::from_secs(300);

pub struct Collector {
    config: Config,
    entries: Vec<Entry>,
}

struct Entry {
    state: Mutex<State>,
    refresh: Notify,
}

#[derive(Default)]
struct State {
    collecting: bool,
    checked_at: Option<i64>,
    error: Option<String>,
    /// The NAS refused the login. Scheduled reads pause, so auto block is not triggered.
    login_rejected: bool,
    hyper_backup: Package<Vec<HyperBackupTask>>,
    active_backup: Package<ActiveBackup>,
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
    pub nas: Vec<NasView>,
    pub tasks: Vec<Task>,
}

#[derive(Serialize)]
pub struct NasView {
    pub name: String,
    pub address: String,
    pub via_quickconnect: bool,
    /// "ok", "partial", "unreachable" or "pending".
    pub state: &'static str,
    pub collecting: bool,
    pub login_rejected: bool,
    pub error: Option<String>,
    pub checked_at: Option<i64>,
    pub hyper_backup: PackageView,
    pub active_backup: PackageView,
}

#[derive(Serialize)]
pub struct PackageView {
    /// "read", "failed", "not_installed" or "pending".
    pub state: &'static str,
    pub error: Option<String>,
    pub warnings: Vec<String>,
}

impl Collector {
    pub fn new(config: Config) -> Self {
        let entries = config.nas.iter().map(|_| Entry {
            state: Mutex::default(),
            refresh: Notify::new(),
        });
        Self {
            entries: entries.collect(),
            config,
        }
    }

    /// Starts one background task per NAS, so a slow NAS does not delay the others.
    pub fn start(self: &Arc<Self>) {
        for index in 0..self.entries.len() {
            let collector = Arc::clone(self);
            tokio::spawn(async move { collector.watch(index).await });
        }
    }

    pub fn refresh(&self) {
        for entry in &self.entries {
            if !entry.lock().collecting {
                entry.refresh.notify_one();
            }
        }
    }

    async fn watch(&self, index: usize) {
        let (nas, entry) = (&self.config.nas[index], &self.entries[index]);
        let interval = Duration::from_secs(u64::from(self.config.interval_minutes) * 60);
        loop {
            entry.lock().collecting = true;
            let result = tokio::time::timeout(READ_TIMEOUT, self.read(nas))
                .await
                .unwrap_or_else(|_| Err(Error::Other("reading the NAS took too long".into())));
            if let Err(error) = &result {
                tracing::warn!("{}: {error}", nas.name);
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

    async fn read(&self, nas: &Nas) -> Result<Report> {
        let password = nas.password()?;
        let mut client = nas.connect().await?;
        client.login(&nas.user, &password, None).await?;
        let now = Utc::now().timestamp();
        let report = backup::read(&client, now, self.config.history_days).await;
        if let Err(error) = client.logout().await {
            tracing::warn!("{}: {error}", nas.name);
        }
        Ok(report)
    }

    pub fn overview(&self, now: i64) -> Overview {
        // Two missed reads mean the data is old, whatever the reason.
        let max_age =
            i64::from(self.config.interval_minutes) * 60 * 2 + READ_TIMEOUT.as_secs() as i64;
        let (mut views, mut tasks) = (Vec::new(), Vec::new());
        for (nas, entry) in self.config.nas.iter().zip(&self.entries) {
            let state = entry.lock();
            state.add_tasks(nas, now, max_age, &mut tasks);
            views.push(state.view(nas));
        }
        tasks.sort_by(|a, b| {
            let key = |task: &Task| (task.health, task.last_success);
            key(a).cmp(&key(b)).then_with(|| a.id.cmp(&b.id))
        });
        Overview {
            generated_at: now,
            interval_minutes: self.config.interval_minutes,
            nas: views,
            tasks,
        }
    }
}

impl Entry {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl State {
    fn apply(&mut self, result: Result<Report>, now: i64) {
        self.collecting = false;
        self.checked_at = Some(now);
        self.login_rejected =
            matches!(&result, Err(Error::Api { method, .. }) if method == "login");
        match result {
            Ok(report) => {
                self.error = None;
                self.hyper_backup.update(report.hyper_backup, now);
                self.active_backup.update(report.active_backup, now);
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn add_tasks(&self, nas: &Nas, now: i64, max_age: i64, tasks: &mut Vec<Task>) {
        let stale = |error: &Option<String>, read_at: i64| {
            self.error.is_some() || error.is_some() || now - read_at > max_age
        };
        let package = &self.hyper_backup;
        if let Some(data) = &package.data {
            let stale = stale(&package.error, package.read_at);
            tasks.extend(status::hyper_backup_tasks(nas, data, stale, now));
        }
        let package = &self.active_backup;
        if let Some(data) = &package.data {
            let stale = stale(&package.error, package.read_at);
            tasks.extend(status::active_backup_tasks(nas, data, stale, now));
        }
    }

    fn view(&self, nas: &Nas) -> NasView {
        let warnings = self.active_backup.data.as_ref();
        let warnings = warnings.map(|abb| abb.warnings.clone()).unwrap_or_default();
        let hyper_backup = self.hyper_backup.view(Vec::new());
        let active_backup = self.active_backup.view(warnings);
        let failed =
            |package: &PackageView| package.error.is_some() || !package.warnings.is_empty();
        let state = if self.error.is_some() {
            "unreachable"
        } else if self.checked_at.is_none() {
            "pending"
        } else if failed(&hyper_backup) || failed(&active_backup) {
            "partial"
        } else {
            "ok"
        };
        let address = match (&nas.host, &nas.quickconnect) {
            (Some(host), _) => format!("{host}:{}", nas.port.unwrap_or(5001)),
            (None, id) => id.clone().unwrap_or_default(),
        };
        NasView {
            name: nas.name.clone(),
            address,
            via_quickconnect: nas.quickconnect.is_some(),
            state,
            collecting: self.collecting,
            login_rejected: self.login_rejected,
            error: self.error.clone(),
            checked_at: self.checked_at,
            hyper_backup,
            active_backup,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::Health;
    use serde_json::json;

    const NOW: i64 = 1_798_300_000;

    fn report(hyper_backup: Section<Vec<HyperBackupTask>>) -> Report {
        Report {
            hyper_backup,
            active_backup: Section::Missing,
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
        let mut tasks = Vec::new();
        state.add_tasks(&Nas::default(), now, 3600, &mut tasks);
        tasks[0].health
    }

    #[test]
    fn losing_the_nas_turns_old_results_stale() {
        let mut state = State::default();
        state.apply(Ok(good()), NOW);
        assert_eq!(health(&state, NOW), Health::Ok);
        state.apply(Err(Error::Unreachable("down".into())), NOW + 60);
        assert_eq!(health(&state, NOW + 60), Health::Stale);
        assert_eq!(state.view(&Nas::default()).state, "unreachable");
        state.apply(Ok(good()), NOW + 120);
        assert_eq!(health(&state, NOW + 120), Health::Ok);
    }

    #[test]
    fn one_unreadable_package_turns_its_tasks_stale() {
        let mut state = State::default();
        state.apply(Ok(good()), NOW);
        state.apply(Ok(report(Section::Failed("permission".into()))), NOW + 60);
        assert_eq!(health(&state, NOW + 60), Health::Stale);
        assert_eq!(state.view(&Nas::default()).state, "partial");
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
}

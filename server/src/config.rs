//! Server settings from `config.toml`. The file is optional; every setting has a default.
//! NAS connections are managed on the web page, see `connections.rs`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::dsm::{Error, Result};

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub listen: SocketAddr,
    pub web_dir: PathBuf,
    /// Holds the connections and the key that encrypts their passwords.
    pub data_dir: PathBuf,
    pub interval_minutes: u32,
    pub history_days: u32,
    pub overdue_hours: OverdueHours,
    /// A volume this full needs attention.
    pub volume_full_percent: u32,
    /// Limits for single tasks, by task name.
    pub task_overdue_hours: HashMap<String, u32>,
    /// Entries of the first version. Imported once, when there are no connections yet.
    pub nas: Vec<LegacyNas>,
}

/// Hours without a successful backup before a task counts as overdue.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OverdueHours {
    pub scheduled: u32,
    /// Tasks started by hand or by an event, which have no next run time.
    pub manual: u32,
}

#[derive(Debug, Deserialize)]
pub struct LegacyNas {
    pub name: String,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub quickconnect: Option<String>,
    pub user: String,
    pub password_env: String,
    pub ca_file: Option<PathBuf>,
    #[serde(default)]
    pub insecure: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen: ([127, 0, 0, 1], 8091).into(),
            web_dir: "../web/out".into(),
            data_dir: "data".into(),
            interval_minutes: 30,
            history_days: 90,
            overdue_hours: OverdueHours::default(),
            volume_full_percent: 90,
            task_overdue_hours: HashMap::new(),
            nas: Vec::new(),
        }
    }
}

impl Default for OverdueHours {
    fn default() -> Self {
        // Three days, so weekday-only schedules are not flagged on Monday morning.
        Self {
            scheduled: 72,
            manual: 168,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let fail = |e: String| Error::Other(format!("{}: {e}", path.display()));
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).map_err(fail),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(fail(e.to_string())),
        }
    }

    fn parse(text: &str) -> std::result::Result<Self, String> {
        let mut config: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        config.interval_minutes = config.interval_minutes.max(5);
        // A success older than the history is invisible, so a longer limit cannot work.
        let limits = config.task_overdue_hours.values().copied();
        let limits = limits.chain([config.overdue_hours.scheduled, config.overdue_hours.manual]);
        if limits.max() > Some(config.history_days.saturating_mul(24)) {
            return Err("an overdue limit is longer than history_days".into());
        }
        if !(1..=100).contains(&config.volume_full_percent) {
            return Err("volume_full_percent must be from 1 to 100".into());
        }
        Ok(config)
    }

    pub fn overdue_limit(&self, task: &str, scheduled: bool) -> u32 {
        let default = if scheduled {
            self.overdue_hours.scheduled
        } else {
            self.overdue_hours.manual
        };
        self.task_overdue_hours
            .get(task)
            .copied()
            .unwrap_or(default)
    }

    /// Without a login, only people at this computer may see or change connections.
    pub fn can_edit(&self) -> bool {
        self.listen.ip().is_loopback()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_file_is_valid() {
        let config = Config::parse(include_str!("../config.example.toml")).unwrap();
        assert!(config.can_edit());
        assert_eq!(config.overdue_limit("Monthly archive", true), 840);
        assert_eq!(config.overdue_limit("Other", true), 72);
        assert_eq!(config.overdue_limit("Other", false), 168);
    }

    #[test]
    fn rejects_mistakes() {
        for text in [
            "unknown = 1",
            "volume_full_percent = 0",
            "[overdue_hours]\nmanual = 99999",
            "[task_overdue_hours]\nT = 99999",
        ] {
            assert!(Config::parse(text).is_err(), "{text}");
        }
    }
}

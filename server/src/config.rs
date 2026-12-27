//! Server settings from `config.toml`. Passwords come from environment variables.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::dsm::{DsmClient, Error, Result, Tls};
use crate::quickconnect;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "default_listen")]
    pub listen: SocketAddr,
    #[serde(default = "default_web_dir")]
    pub web_dir: PathBuf,
    #[serde(default = "default_interval")]
    pub interval_minutes: u32,
    #[serde(default = "default_history")]
    pub history_days: u32,
    #[serde(default)]
    pub overdue_hours: OverdueHours,
    #[serde(default)]
    pub nas: Vec<Nas>,
}

/// Hours without a successful backup before a task counts as overdue.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OverdueHours {
    pub scheduled: u32,
    /// Tasks started by hand or by an event, which have no next run time.
    pub manual: u32,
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

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Nas {
    pub name: String,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub quickconnect: Option<String>,
    pub user: String,
    pub password_env: String,
    pub ca_file: Option<PathBuf>,
    pub insecure: bool,
    pub overdue_hours: Option<OverdueHours>,
    /// Limits for single tasks, by task name.
    pub task_overdue_hours: HashMap<String, u32>,
}

fn default_listen() -> SocketAddr {
    ([127, 0, 0, 1], 8091).into()
}

fn default_web_dir() -> PathBuf {
    "../web/out".into()
}

fn default_interval() -> u32 {
    30
}

fn default_history() -> u32 {
    90
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| Error::Other(format!("cannot read {}: {e}", path.display())))?;
        Self::parse(&text).map_err(|e| Error::Other(format!("{}: {e}", path.display())))
    }

    fn parse(text: &str) -> Result<Self> {
        let mut config: Self = toml::from_str(text).map_err(|e| Error::Other(e.to_string()))?;
        config.interval_minutes = config.interval_minutes.max(5);
        for nas in &mut config.nas {
            nas.overdue_hours.get_or_insert(config.overdue_hours);
        }
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        if self.nas.is_empty() {
            return Err(Error::Other("no [[nas]] is configured".into()));
        }
        let mut names = HashSet::new();
        for nas in &self.nas {
            let fail = |reason: &str| Err(Error::Other(format!("NAS \"{}\": {reason}", nas.name)));
            if nas.name.is_empty() || nas.user.is_empty() || nas.password_env.is_empty() {
                return fail("name, user and password_env are required");
            }
            if !names.insert(&nas.name) {
                return fail("the name is used twice");
            }
            match (&nas.host, &nas.quickconnect) {
                (Some(_), None) if nas.insecure && nas.ca_file.is_some() => {
                    return fail("use either ca_file or insecure");
                }
                (Some(_), None) => {}
                (None, Some(id)) => {
                    if nas.port.is_some() || nas.insecure || nas.ca_file.is_some() {
                        return fail("port, insecure and ca_file do not apply to quickconnect");
                    }
                    quickconnect::parse_id(id)?;
                }
                _ => return fail("set exactly one of host and quickconnect"),
            }
            // A success older than the history is invisible, so a longer limit cannot work.
            let limits = nas.overdue_hours.unwrap_or_default();
            let longest = nas.task_overdue_hours.values().copied();
            let longest = longest.chain([limits.scheduled, limits.manual]).max();
            if longest > Some(self.history_days.saturating_mul(24)) {
                return fail("an overdue limit is longer than history_days");
            }
        }
        Ok(())
    }
}

impl Nas {
    pub fn overdue_limit(&self, task: &str, scheduled: bool) -> u32 {
        let limits = self.overdue_hours.unwrap_or_default();
        let default = if scheduled {
            limits.scheduled
        } else {
            limits.manual
        };
        self.task_overdue_hours
            .get(task)
            .copied()
            .unwrap_or(default)
    }

    pub fn password(&self) -> Result<String> {
        std::env::var(&self.password_env)
            .ok()
            .filter(|password| !password.is_empty())
            .ok_or_else(|| Error::Other(format!("{} is not set", self.password_env)))
    }

    pub async fn connect(&self) -> Result<DsmClient> {
        if let Some(link) = &self.quickconnect {
            return DsmClient::connect_quickconnect(&quickconnect::parse_id(link)?).await;
        }
        let tls = match &self.ca_file {
            _ if self.insecure => Tls::Insecure,
            Some(path) => Tls::CaFile(
                std::fs::read(path)
                    .map_err(|e| Error::Other(format!("cannot read {}: {e}", path.display())))?,
            ),
            None => Tls::System,
        };
        let host = self.host.as_deref().unwrap_or_default();
        DsmClient::connect(host, self.port.unwrap_or(5001), tls).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAS: &str = "[[nas]]\nname = \"A\"\nuser = \"u\"\npassword_env = \"P\"\n";

    #[test]
    fn example_file_is_valid() {
        let config = Config::parse(include_str!("../config.example.toml")).unwrap();
        assert!(config.listen.ip().is_loopback());
        assert_eq!(config.nas[1].overdue_limit("Monthly archive", true), 840);
        assert_eq!(config.nas[1].overdue_limit("Other", true), 72);
        assert_eq!(config.nas[1].overdue_limit("Other", false), 168);
    }

    #[test]
    fn rejects_mistakes() {
        for text in [
            String::new(),
            NAS.to_string(),
            format!("{NAS}host = \"h\"\nquickconnect = \"q\""),
            format!("{NAS}quickconnect = \"q\"\ninsecure = true"),
            format!("{NAS}host = \"h\"\npassword = \"secret\""),
            format!("{NAS}host = \"h\"\n{NAS}host = \"h\""),
            format!("{NAS}host = \"h\"\n[nas.task_overdue_hours]\nT = 99999"),
        ] {
            assert!(Config::parse(&text).is_err(), "{text}");
        }
    }
}

//! Read-only probe: prints one NAS's backup status for comparison with the DSM UI.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use chrono::{Local, TimeZone, Utc};
use clap::Parser;
use serde_json::Value;
use synology_nas_check::backup::{
    self, ActiveBackup, HyperBackupTask, Report, Section, abb_outcome, hyper_backup_outcome,
};
use synology_nas_check::dsm::{DsmClient, Error, Result, Tls};
use synology_nas_check::hardware::{self, Hardware};
use synology_nas_check::quickconnect;
use synology_nas_check::redact::redact;

/// Read-only probe of NAS backup status. The password comes from NAS_PASSWORD or a prompt.
#[derive(Parser)]
struct Args {
    /// IP address or host name of the NAS
    #[arg(long, env = "NAS_HOST", required_unless_present = "quickconnect")]
    host: Option<String>,
    /// QuickConnect ID or link, used instead of --host. Traffic passes through Synology's servers
    #[arg(long, value_name = "ID", conflicts_with_all = ["port", "ca_file", "insecure"])]
    quickconnect: Option<String>,
    /// DSM HTTPS port
    #[arg(long, default_value_t = 5001)]
    port: u16,
    /// DSM account
    #[arg(long, env = "NAS_USER")]
    user: String,
    /// Prompt for a 2-step verification code
    #[arg(long)]
    otp: bool,
    /// Days of ABB history to read
    #[arg(long, default_value_t = 90, value_parser = clap::value_parser!(u32).range(1..))]
    days: u32,
    /// Also save raw responses (passwords, tokens, accounts and device IPs masked)
    #[arg(long, value_name = "FILE")]
    json: Option<PathBuf>,
    /// PEM file of a self-signed certificate or private CA
    #[arg(long, value_name = "FILE", conflicts_with = "insecure")]
    ca_file: Option<PathBuf>,
    /// Skip certificate verification; over the internet, someone in between could read the password
    #[arg(long)]
    insecure: bool,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    let report = match probe(&args).await {
        Ok(report) => report,
        Err(error) => {
            eprintln!("Error: {error}");
            return ExitCode::from(2);
        }
    };
    print_report(&report, args.days);
    if let Some(path) = &args.json {
        if let Err(error) = save(&report, path) {
            eprintln!("Error: cannot write {}: {error}", path.display());
            return ExitCode::from(1);
        }
        println!("\nRaw responses saved to {}", path.display());
    }
    ExitCode::from(u8::from(!report.is_complete()))
}

async fn probe(args: &Args) -> Result<Report> {
    let mut client = connect(args).await?;
    let input = |e: std::io::Error| Error::Other(format!("cannot read input: {e}"));
    let password = match std::env::var("NAS_PASSWORD") {
        Ok(password) if !password.is_empty() => password,
        _ => rpassword::prompt_password("DSM password: ").map_err(input)?,
    };
    let mut otp = None;
    if args.otp {
        print!("2-step verification code: ");
        std::io::stdout().flush().map_err(input)?;
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map_err(input)?;
        otp = Some(line.trim().to_string());
    }
    client.login(&args.user, &password, otp.as_deref()).await?;
    let report = backup::read(&client, Utc::now().timestamp(), args.days).await;
    if let Err(error) = client.logout().await {
        eprintln!("Logout failed (results are not affected): {error}");
    }
    Ok(report)
}

async fn connect(args: &Args) -> Result<DsmClient> {
    if let Some(link) = &args.quickconnect {
        let id = quickconnect::parse_id(link)?;
        eprintln!("Connecting through QuickConnect: Synology's servers can see this traffic");
        return DsmClient::connect_quickconnect(&id).await;
    }
    let tls = if args.insecure {
        eprintln!("Warning: the NAS certificate is not verified");
        Tls::Insecure
    } else if let Some(path) = &args.ca_file {
        Tls::CaFile(std::fs::read(path).map_err(|e| {
            Error::Other(format!(
                "cannot read certificate file {}: {e}",
                path.display()
            ))
        })?)
    } else {
        Tls::System
    };
    let host = args.host.as_deref().unwrap_or_default();
    DsmClient::connect(host, args.port, tls).await
}

fn save(report: &Report, path: &PathBuf) -> std::io::Result<()> {
    let mut value = serde_json::to_value(report)?;
    redact(&mut value);
    std::fs::write(path, serde_json::to_string_pretty(&value)?)
}

fn print_report(report: &Report, days: u32) {
    print_section("Hyper Backup", &report.hyper_backup, |tasks| {
        print_hyper_backup(tasks)
    });
    print_section("Active Backup for Business", &report.active_backup, |abb| {
        print_abb(abb, days)
    });
    print_section("NAS", &report.hardware, print_hardware);
}

fn print_section<T>(title: &str, section: &Section<T>, show: impl Fn(&T)) {
    match section {
        Section::Missing => {
            println!("\n[{title}] API not available; the package may not be installed or running")
        }
        Section::Failed(error) => println!("\n[{title}] read failed: {error}"),
        Section::Read(data) => {
            println!("\n[{title}]");
            show(data);
        }
    }
}

/// Strings are shown unquoted; missing and empty values become `fallback`.
fn text(value: &Value, fallback: &str) -> String {
    match value {
        Value::Null => fallback.into(),
        Value::String(s) if s.is_empty() => fallback.into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn first<'a>(status: &'a Value, keys: [&str; 2]) -> &'a Value {
    let value = &status[keys[0]];
    if value.is_null() || value == "" {
        &status[keys[1]]
    } else {
        value
    }
}

fn print_hyper_backup(tasks: &Vec<HyperBackupTask>) {
    println!("Tasks: {}", tasks.len());
    for entry in tasks {
        println!("\n- {}", text(&entry.task["name"], "unnamed"));
        let status = match &entry.status {
            Ok(status) => status,
            Err(error) => {
                println!("    Read failed: {error}");
                continue;
            }
        };
        println!("    Result: {}", hyper_backup_outcome(status).label());
        println!(
            "    Raw codes: state={} status={} result={} error={}",
            text(&status["state"], "none"),
            text(&status["status"], "none"),
            text(&status["last_bkp_result"], "none"),
            text(
                first(status, ["last_bkp_error", "last_bkp_error_code"]),
                "none"
            ),
        );
        println!(
            "    Last success: {} (NAS local time)",
            text(&status["last_bkp_success_time"], "not provided by the NAS")
        );
        println!(
            "    Last end: {}  Next run: {}",
            text(
                first(status, ["last_bkp_end_time", "last_bkp_time"]),
                "none"
            ),
            text(&status["next_bkp_time"], "not scheduled"),
        );
    }
}

fn print_hardware(data: &Hardware) {
    let system = data.system.as_ref().unwrap_or(&Value::Null);
    println!(
        "Model: {}  {}",
        text(&system["model"], "unknown"),
        text(&system["version_string"], "")
    );
    for warning in &data.warnings {
        println!("  Warning: {warning}");
    }
    // No limit of its own: how full is too full is a setting of the server.
    let details = hardware::details(data, 100);
    let codes = |codes: &[String]| {
        if codes.is_empty() {
            "normal".to_string()
        } else {
            codes.join(" ")
        }
    };
    for (kind, spaces) in [("Volume", &details.volumes), ("Pool", &details.pools)] {
        for space in spaces {
            println!(
                "- {kind} {}: {:?} ({})  RAID: {}",
                space.id,
                space.level,
                codes(&space.codes),
                space.raid.as_deref().unwrap_or("unknown")
            );
        }
    }
    for disk in &details.disks {
        println!(
            "- {} {}: {:?} ({})  {}",
            disk.name,
            disk.model,
            disk.level,
            codes(&disk.codes),
            disk.temperature
                .map_or("no temperature".into(), |t| format!("{t} °C"))
        );
    }
}

fn time(row: &Option<Value>, missing: &str) -> String {
    row.as_ref()
        .and_then(|row| row["time_end"].as_i64())
        .filter(|epoch| *epoch > 0)
        .and_then(|epoch| Local.timestamp_opt(epoch, 0).single())
        .map_or_else(
            || missing.into(),
            |t| t.format("%Y-%m-%d %H:%M").to_string(),
        )
}

fn result(row: &Option<Value>) -> String {
    match row {
        Some(row) => format!(
            "{} (code {})",
            abb_outcome(row).label(),
            text(&row["status"], "none")
        ),
        None => "no record".into(),
    }
}

fn print_abb(abb: &ActiveBackup, days: u32) {
    println!("Tasks: {}", abb.tasks.len());
    for warning in &abb.warnings {
        println!("  Warning: {warning}");
    }
    let none = format!("none in the last {days} days");
    let missing = |known: bool| {
        if known {
            none.as_str()
        } else {
            "cannot determine"
        }
    };
    let devices_known = abb.history_complete && abb.devices_read;
    for entry in &abb.tasks {
        let kind = match entry.task["backup_type"].as_i64() {
            Some(1) => "VM",
            Some(2) => "PC",
            Some(3) => "Physical server",
            Some(4) => "File server",
            Some(5) => "NAS",
            _ => "Unknown type",
        };
        println!("\n- {} ({kind})", text(&entry.task["task_name"], "unnamed"));
        println!(
            "    Last result: {}  Ended: {}",
            result(&entry.last_result),
            time(&entry.last_result, "none")
        );
        println!(
            "    Last success: {}",
            time(&entry.last_success, missing(abb.history_complete))
        );
        for item in &entry.devices {
            println!(
                "    Device {}: {}  Last success: {}",
                text(&item.device["host_name"], "unnamed"),
                if abb.devices_read {
                    result(&item.last)
                } else {
                    "cannot determine".into()
                },
                time(&item.last_success, missing(devices_known)),
            );
        }
        let problems: Vec<_> = entry
            .details
            .iter()
            .filter(|r| r["log_level"] == 0 || r["log_level"] == 1)
            .collect();
        for row in problems.iter().take(10) {
            let mut extra = row["other_params"].clone();
            redact(&mut extra);
            println!(
                "    {}: log_type={} error_code={} {extra}",
                if row["log_level"] == 0 {
                    "Error"
                } else {
                    "Warning"
                },
                row["log_type"],
                row["error_code"],
            );
        }
        if problems.len() > 10 {
            println!("    {} more, see the --json output", problems.len() - 10);
        }
    }
}

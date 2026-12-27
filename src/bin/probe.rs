//! 唯讀測試：讀取一台 NAS 的備份狀態，印出來與 DSM 畫面比對。

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use chrono::{Local, TimeZone, Utc};
use clap::Parser;
use serde_json::Value;
use synology_nas_check::backup::{
    self, ActiveBackup, HyperBackupTask, Report, Section, abb_label, hyper_backup_label,
};
use synology_nas_check::dsm::{DsmClient, Error, Result, Tls};
use synology_nas_check::redact::redact;

/// 唯讀測試 NAS 備份狀態。密碼由 NAS_PASSWORD 環境變數或執行時輸入取得。
#[derive(Parser)]
struct Args {
    /// NAS 內網位址
    #[arg(long, env = "NAS_HOST")]
    host: String,
    /// DSM HTTPS 連接埠
    #[arg(long, default_value_t = 5001)]
    port: u16,
    /// DSM 帳號
    #[arg(long, env = "NAS_USER")]
    user: String,
    /// 帳號有兩步驟驗證時，執行時詢問驗證碼
    #[arg(long)]
    otp: bool,
    /// ABB 紀錄往回查幾天
    #[arg(long, default_value_t = 90, value_parser = clap::value_parser!(u32).range(1..))]
    days: u32,
    /// 另存原始回應（已遮蔽密碼、權杖、帳號與裝置 IP）
    #[arg(long, value_name = "檔案")]
    json: Option<PathBuf>,
    /// 自簽憑證或私有 CA 的 PEM 檔
    #[arg(long, value_name = "檔案", conflicts_with = "insecure")]
    ca_file: Option<PathBuf>,
    /// 不驗證憑證，只在信任的內網使用
    #[arg(long)]
    insecure: bool,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    let report = match probe(&args).await {
        Ok(report) => report,
        Err(error) => {
            eprintln!("錯誤：{error}");
            return ExitCode::from(2);
        }
    };
    print_report(&report, args.days);
    if let Some(path) = &args.json {
        if let Err(error) = save(&report, path) {
            eprintln!("錯誤：無法寫入 {}：{error}", path.display());
            return ExitCode::from(1);
        }
        println!("\n原始回應已存到 {}", path.display());
    }
    ExitCode::from(u8::from(!report.is_complete()))
}

async fn probe(args: &Args) -> Result<Report> {
    let tls = if args.insecure {
        eprintln!("注意：未驗證 NAS 憑證");
        Tls::Insecure
    } else if let Some(path) = &args.ca_file {
        Tls::CaFile(
            std::fs::read(path)
                .map_err(|e| Error::Other(format!("無法讀取憑證檔 {}：{e}", path.display())))?,
        )
    } else {
        Tls::System
    };
    let mut client = DsmClient::connect(&args.host, args.port, tls).await?;
    let input = |e: std::io::Error| Error::Other(format!("無法讀取輸入：{e}"));
    let password = match std::env::var("NAS_PASSWORD") {
        Ok(password) if !password.is_empty() => password,
        _ => {
            // 提示文字由標準輸出印，rpassword 直接寫主控台時中文在 Windows 會變亂碼。
            print!("DSM 密碼：");
            std::io::stdout().flush().map_err(input)?;
            rpassword::read_password().map_err(input)?
        }
    };
    let mut otp = None;
    if args.otp {
        print!("兩步驟驗證碼：");
        std::io::stdout().flush().map_err(input)?;
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map_err(input)?;
        otp = Some(line.trim().to_string());
    }
    client.login(&args.user, &password, otp.as_deref()).await?;
    let report = backup::read(&client, Utc::now().timestamp(), args.days).await;
    if let Err(error) = client.logout().await {
        eprintln!("登出失敗（不影響結果）：{error}");
    }
    Ok(report)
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
}

fn print_section<T>(title: &str, section: &Section<T>, show: impl Fn(&T)) {
    match section {
        Section::Missing => println!("\n【{title}】這台 NAS 沒有提供 API，可能未安裝或未啟動"),
        Section::Failed(error) => println!("\n【{title}】讀取失敗：{error}"),
        Section::Read(data) => {
            println!("\n【{title}】");
            show(data);
        }
    }
}

/// 字串不加引號；缺少的值與空字串顯示 `fallback`。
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
    println!("共 {} 個工作", tasks.len());
    for entry in tasks {
        println!("\n- {}", text(&entry.task["name"], "未命名"));
        let status = match &entry.status {
            Ok(status) => status,
            Err(error) => {
                println!("    讀取失敗：{error}");
                continue;
            }
        };
        println!("    判讀：{}", hyper_backup_label(status));
        println!(
            "    原始代碼：state={} status={} result={} error={}",
            text(&status["state"], "無"),
            text(&status["status"], "無"),
            text(&status["last_bkp_result"], "無"),
            text(
                first(status, ["last_bkp_error", "last_bkp_error_code"]),
                "無"
            ),
        );
        println!(
            "    上次成功：{}（NAS 當地時間）",
            text(&status["last_bkp_success_time"], "NAS 未提供")
        );
        println!(
            "    上次結束：{}　下次執行：{}",
            text(first(status, ["last_bkp_end_time", "last_bkp_time"]), "無"),
            text(&status["next_bkp_time"], "無排程"),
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
        Some(row) => format!("{}（代碼 {}）", abb_label(row), text(&row["status"], "無")),
        None => "沒有紀錄".into(),
    }
}

fn print_abb(abb: &ActiveBackup, days: u32) {
    println!("共 {} 個工作", abb.tasks.len());
    for warning in &abb.warnings {
        println!("  注意：{warning}");
    }
    let none = format!("近 {days} 天內沒有");
    let missing = |known: bool| if known { none.as_str() } else { "無法確認" };
    let devices_known = abb.history_complete && abb.devices_read;
    for entry in &abb.tasks {
        let kind = match entry.task["backup_type"].as_i64() {
            Some(1) => "虛擬機",
            Some(2) => "PC",
            Some(3) => "實體伺服器",
            Some(4) => "檔案伺服器",
            Some(5) => "NAS",
            _ => "未知類型",
        };
        println!("\n- {}（{kind}）", text(&entry.task["task_name"], "未命名"));
        println!(
            "    上次結果：{}　結束：{}",
            result(&entry.last_result),
            time(&entry.last_result, "無")
        );
        println!(
            "    上次成功：{}",
            time(&entry.last_success, missing(abb.history_complete))
        );
        for item in &entry.devices {
            println!(
                "    裝置 {}：{}　上次成功：{}",
                text(&item.device["host_name"], "未命名"),
                if abb.devices_read {
                    result(&item.last)
                } else {
                    "無法確認".into()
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
                "    {}：log_type={} error_code={} {extra}",
                if row["log_level"] == 0 {
                    "錯誤"
                } else {
                    "警告"
                },
                row["log_type"],
                row["error_code"],
            );
        }
        if problems.len() > 10 {
            println!("    另有 {} 筆，見 --json 輸出", problems.len() - 10);
        }
    }
}

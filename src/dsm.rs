//! DSM Web API 連線。只送得出唯讀清單裡的呼叫。

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use reqwest::{Certificate, Client, redirect};
use serde::Deserialize;
use serde_json::Value;

/// login / logout 只建立與結束連線階段，其餘都是查詢。
const READ_ONLY_CALLS: [(&str, &str); 9] = [
    ("SYNO.API.Info", "query"),
    ("SYNO.API.Auth", "login"),
    ("SYNO.API.Auth", "logout"),
    ("SYNO.Backup.Task", "list"),
    ("SYNO.Backup.Task", "status"),
    ("SYNO.ActiveBackup.Task", "list"),
    ("SYNO.ActiveBackup.Log", "list_result"),
    ("SYNO.ActiveBackup.Log", "list_result_detail"),
    ("SYNO.ActiveBackup.Overview", "list_device_transfer_size"),
];

const SESSION: &str = "BackupProbe";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{api} {method} 失敗：{}（代碼 {code}）", reason(.method, *.code))]
    Api {
        api: String,
        method: String,
        code: i64,
    },
    #[error("連不到 NAS：{0}")]
    Unreachable(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

fn reason(method: &str, code: i64) -> &'static str {
    match (method, code) {
        ("login", 400) => "帳號或密碼錯誤",
        ("login", 401) => "帳號已停用",
        ("login", 402) => "權限不足",
        ("login", 403) => "需要兩步驟驗證碼，請加上 --otp",
        ("login", 404) => "兩步驟驗證碼錯誤",
        ("login", 406) => "此帳號必須啟用兩步驟驗證",
        ("login", 407) => "來源 IP 已被 NAS 封鎖",
        ("login", 408 | 409) => "密碼已過期",
        ("login", 410) => "必須先變更密碼",
        (_, 102) => "API 不存在",
        (_, 103) => "方法不存在",
        (_, 104) => "不支援此版本",
        (_, 105) => "權限不足",
        (_, 106) => "連線階段逾時",
        (_, 107) => "重複登入而中斷",
        (_, 119) => "連線階段無效",
        _ => "未知原因",
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiInfo {
    path: String,
    min_version: u32,
    max_version: u32,
}

pub enum Tls {
    System,
    CaFile(Vec<u8>),
    Insecure,
}

pub struct DsmClient {
    http: Client,
    base_url: String,
    apis: HashMap<String, ApiInfo>,
    sid: Option<String>,
    token: Option<String>,
}

impl DsmClient {
    /// 建立 HTTPS 連線設定。主機解析到公網位址時拒絕。
    pub async fn connect(host: &str, port: u16, tls: Tls) -> Result<Self> {
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
            .await
            .map_err(|e| Error::Other(format!("無法解析主機名稱 {host}：{e}")))?
            .collect();
        if let Some(public) = addresses.iter().find(|a| !is_private(a.ip())) {
            return Err(Error::Other(format!(
                "{host} 解析到公網位址 {}，已停止。請改用內網或 VPN 位址",
                public.ip()
            )));
        }
        let mut builder = Client::builder().resolve_to_addrs(host, &addresses);
        builder = match tls {
            Tls::System => builder,
            Tls::Insecure => builder.tls_danger_accept_invalid_certs(true),
            Tls::CaFile(pem) => {
                let certs = Certificate::from_pem_bundle(&pem)
                    .map_err(|e| Error::Other(format!("憑證檔格式錯誤：{}", chain(&e))))?;
                if certs.is_empty() {
                    return Err(Error::Other("憑證檔裡沒有 PEM 憑證".into()));
                }
                builder.tls_certs_only(certs)
            }
        };
        let url_host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        Self::build(builder, format!("https://{url_host}:{port}"))
    }

    /// 不加密的連線，只給本機模擬 NAS 測試使用。
    #[doc(hidden)]
    pub fn for_test(base_url: String) -> Result<Self> {
        Self::build(Client::builder(), base_url)
    }

    fn build(builder: reqwest::ClientBuilder, base_url: String) -> Result<Self> {
        // 不走系統代理，也不跟隨轉址，避免帳密送到 NAS 以外的主機。
        let http = builder
            .no_proxy()
            .redirect(redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| Error::Other(format!("無法建立連線設定：{}", chain(&e))))?;
        Ok(Self {
            http,
            base_url,
            apis: HashMap::new(),
            sid: None,
            token: None,
        })
    }

    async fn request(
        &self,
        path: &str,
        api: &str,
        method: &str,
        version: u32,
        params: &[(String, String)],
    ) -> Result<Value> {
        if !READ_ONLY_CALLS.contains(&(api, method)) {
            return Err(Error::Other(format!(
                "已阻擋不在唯讀清單的呼叫：{api} {method}"
            )));
        }
        let mut form = vec![
            ("api".to_string(), api.to_string()),
            ("method".to_string(), method.to_string()),
            ("version".to_string(), version.to_string()),
        ];
        form.extend_from_slice(params);
        let mut request = self
            .http
            .post(format!("{}/webapi/{path}", self.base_url))
            .form(&form);
        if let Some(token) = &self.token {
            request = request.header("X-SYNO-TOKEN", token);
        }
        let response = request
            .send()
            .await
            .map_err(|e| Error::Unreachable(chain(&e.without_url())))?;
        if !response.status().is_success() {
            return Err(Error::Other(format!(
                "NAS 回應 HTTP {}，請確認位址與連接埠",
                response.status().as_u16()
            )));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|e| Error::Unreachable(chain(&e.without_url())))?;
        let mut body: Value = serde_json::from_slice(&bytes)
            .map_err(|_| Error::Other("回應不是 JSON，這個位址可能不是 DSM".into()))?;
        if body["success"] != true {
            return Err(Error::Api {
                api: api.into(),
                method: method.into(),
                code: body["error"]["code"].as_i64().unwrap_or(-1),
            });
        }
        Ok(body["data"].take())
    }

    fn api(&self, name: &str) -> Result<&ApiInfo> {
        self.apis
            .get(name)
            .ok_or_else(|| Error::Other(format!("NAS 沒有提供 {name}")))
    }

    pub fn has(&self, name: &str) -> bool {
        self.apis.contains_key(name)
    }

    /// 查詢 NAS 提供哪些 API，再登入。密碼錯誤不重試，避免觸發自動封鎖。
    pub async fn login(&mut self, user: &str, password: &str, otp: Option<&str>) -> Result<()> {
        let query = [("query".to_string(), "all".to_string())];
        let listing = self
            .request("query.cgi", "SYNO.API.Info", "query", 1, &query)
            .await?;
        self.apis = listing
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(name, info)| {
                Some((name.clone(), serde_json::from_value(info.clone()).ok()?))
            })
            .collect();

        let info = self.api("SYNO.API.Auth")?;
        let mut params: Vec<(String, String)> = [
            ("account", user),
            ("passwd", password),
            ("session", SESSION),
            ("format", "sid"),
            ("enable_syno_token", "yes"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .to_vec();
        if let Some(otp) = otp {
            params.push(("otp_code".into(), otp.into()));
        }
        let version = info.max_version.min(6);
        let data = self
            .request(&info.path, "SYNO.API.Auth", "login", version, &params)
            .await?;
        self.sid = data["sid"].as_str().map(Into::into);
        self.token = data["synotoken"].as_str().map(Into::into);
        if self.sid.is_none() {
            return Err(Error::Other("登入後沒有取得連線階段".into()));
        }
        Ok(())
    }

    /// `params` 必須是 JSON 物件，每個值以 JSON 編碼送出。
    pub async fn call(&self, api: &str, method: &str, params: Value) -> Result<Value> {
        let info = self.api(api)?;
        let mut form: Vec<(String, String)> = params
            .as_object()
            .into_iter()
            .flatten()
            .map(|(key, value)| (key.clone(), value.to_string()))
            .collect();
        form.push(("_sid".into(), self.sid.clone().unwrap_or_default()));
        self.request(&info.path, api, method, info.min_version, &form)
            .await
    }

    pub async fn logout(&mut self) -> Result<()> {
        let Some(sid) = self.sid.take() else {
            return Ok(());
        };
        let info = self.api("SYNO.API.Auth")?;
        let params = [
            ("session".to_string(), SESSION.to_string()),
            ("_sid".to_string(), sid),
        ];
        let version = info.max_version.min(6);
        self.request(&info.path, "SYNO.API.Auth", "logout", version, &params)
            .await?;
        Ok(())
    }
}

/// 展開錯誤原因，否則憑證錯誤只會顯示「無法送出請求」。
fn chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(inner) = source {
        text = format!("{text}: {inner}");
        source = inner.source();
    }
    if text.contains("InvalidContentType") {
        text.push_str("。這個連接埠可能是 HTTP，請改用 DSM 的 HTTPS 埠（預設 5001）");
    }
    if text.to_lowercase().contains("certificate") {
        text.push_str("。憑證驗證失敗時，請用 --ca-file 指定憑證，或在信任的內網加上 --insecure");
    }
    text
}

/// 內網、本機、link-local，以及 Tailscale 等 VPN 使用的 100.64.0.0/10。
fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || (a == 100 && b & 0xc0 == 64)
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_private(IpAddr::V4(v4)),
            None => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_private_addresses() {
        for ip in [
            "192.168.1.2",
            "10.0.0.1",
            "172.16.0.1",
            "127.0.0.1",
            "100.100.1.1",
            "fd00::1",
        ] {
            assert!(is_private(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "8.8.8.8",
            "100.128.0.1",
            "172.32.0.1",
            "2001:4860:4860::8888",
            "::ffff:8.8.8.8",
        ] {
            assert!(!is_private(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn refuses_public_host() {
        let error = DsmClient::connect("8.8.8.8", 5001, Tls::System)
            .await
            .err()
            .unwrap();
        assert!(error.to_string().contains("公網"));
    }

    #[tokio::test]
    async fn write_calls_are_blocked_before_sending() {
        let mut client = DsmClient::for_test("http://127.0.0.1:1".into()).unwrap();
        let info = json!({"path": "entry.cgi", "minVersion": 1, "maxVersion": 1});
        client.apis.insert(
            "SYNO.Backup.Task".into(),
            serde_json::from_value(info).unwrap(),
        );
        let error = client
            .call("SYNO.Backup.Task", "backup", json!({"task_id": 1}))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("已阻擋"), "{error}");
    }
}

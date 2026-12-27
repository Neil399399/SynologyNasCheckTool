//! DSM Web API client. Only calls on the read-only list can be sent.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use reqwest::{Certificate, Client, redirect};
use serde::Deserialize;
use serde_json::Value;

use crate::quickconnect;

/// login / logout only open and close the session; everything else is a query.
const READ_ONLY_CALLS: [(&str, &str); 12] = [
    ("SYNO.API.Info", "query"),
    ("SYNO.API.Auth", "login"),
    ("SYNO.API.Auth", "logout"),
    ("SYNO.Backup.Task", "list"),
    ("SYNO.Backup.Task", "status"),
    ("SYNO.ActiveBackup.Task", "list"),
    ("SYNO.ActiveBackup.Log", "list_result"),
    ("SYNO.ActiveBackup.Log", "list_result_detail"),
    ("SYNO.ActiveBackup.Overview", "list_device_transfer_size"),
    ("SYNO.Storage.CGI.Storage", "load_info"),
    ("SYNO.DSM.Info", "getinfo"),
    ("SYNO.Core.System.Utilization", "get"),
];

const SESSION: &str = "BackupProbe";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{api} {method} failed: {} (code {code})", reason(.method, *.code))]
    Api {
        api: String,
        method: String,
        code: i64,
    },
    #[error("cannot reach the NAS: {0}")]
    Unreachable(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

fn reason(method: &str, code: i64) -> &'static str {
    match (method, code) {
        ("login", 400) => "wrong account or password",
        ("login", 401) => "account is disabled",
        ("login", 402) => "permission denied",
        ("login", 403) => "2-step verification code required, add --otp",
        ("login", 404) => "wrong 2-step verification code",
        ("login", 406) => "this account must enable 2-step verification",
        ("login", 407) => "this computer's IP is blocked by the NAS",
        ("login", 408 | 409) => "password has expired",
        ("login", 410) => "password must be changed first",
        (_, 102) => "API does not exist",
        (_, 103) => "method does not exist",
        (_, 104) => "version not supported",
        (_, 105) => "permission denied",
        (_, 106) => "session timed out",
        (_, 107) => "session interrupted by a duplicate login",
        (_, 119) => "invalid session",
        _ => "unknown reason",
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
    /// Sent as Origin and Referer; the QuickConnect portal expects them.
    origin: Option<String>,
    sid: Option<String>,
    token: Option<String>,
}

impl DsmClient {
    /// Prepares an HTTPS client. Refuses hosts that resolve to a public address.
    pub async fn connect(host: &str, port: u16, tls: Tls) -> Result<Self> {
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
            .await
            .map_err(|e| Error::Other(format!("cannot resolve host {host}: {e}")))?
            .collect();
        if let Some(public) = addresses.iter().find(|a| !is_private(a.ip())) {
            return Err(Error::Other(format!(
                "{host} resolves to public address {}; stopped. Use a LAN or VPN address",
                public.ip()
            )));
        }
        let mut builder = Client::builder().resolve_to_addrs(host, &addresses);
        builder = match tls {
            Tls::System => builder,
            Tls::Insecure => builder.tls_danger_accept_invalid_certs(true),
            Tls::CaFile(pem) => {
                let certs = Certificate::from_pem_bundle(&pem).map_err(|e| {
                    Error::Other(format!("invalid certificate file: {}", chain(&e)))
                })?;
                if certs.is_empty() {
                    return Err(Error::Other(
                        "no PEM certificate found in the certificate file".into(),
                    ));
                }
                builder.tls_certs_only(certs)
            }
        };
        let url_host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        Ok(Self::new(
            build_http(builder)?,
            format!("https://{url_host}:{port}"),
        ))
    }

    /// Connects through Synology's QuickConnect portal. Certificates are always verified.
    pub async fn connect_quickconnect(id: &str) -> Result<Self> {
        let http = build_http(Client::builder())?;
        let origin = quickconnect::open(&http, id).await?;
        let mut client = Self::new(http, origin.clone());
        client.origin = Some(origin);
        Ok(client)
    }

    /// Unencrypted client, only for tests against a local fake NAS.
    #[doc(hidden)]
    pub fn for_test(base_url: String) -> Result<Self> {
        Ok(Self::new(build_http(Client::builder())?, base_url))
    }

    fn new(http: Client, base_url: String) -> Self {
        Self {
            http,
            base_url,
            apis: HashMap::new(),
            origin: None,
            sid: None,
            token: None,
        }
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
                "blocked a call that is not on the read-only list: {api} {method}"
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
        if let Some(origin) = &self.origin {
            request = request.header("Origin", origin).header("Referer", origin);
        }
        let response = request
            .send()
            .await
            .map_err(|e| Error::Unreachable(chain(&e.without_url())))?;
        if !response.status().is_success() {
            return Err(Error::Other(format!(
                "the NAS answered HTTP {}; check the address and port",
                response.status().as_u16()
            )));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|e| Error::Unreachable(chain(&e.without_url())))?;
        let mut body: Value = serde_json::from_slice(&bytes).map_err(|_| {
            Error::Other("the response is not JSON; this address may not be DSM".into())
        })?;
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
            .ok_or_else(|| Error::Other(format!("the NAS does not provide {name}")))
    }

    pub fn has(&self, name: &str) -> bool {
        self.apis.contains_key(name)
    }

    /// Discovers the available APIs, then logs in. Never retries, to avoid triggering auto block.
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
            return Err(Error::Other("login returned no session".into()));
        }
        Ok(())
    }

    /// `params` must be a JSON object; each value is sent JSON-encoded.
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

fn build_http(builder: reqwest::ClientBuilder) -> Result<Client> {
    // No system proxy and no redirects, so credentials only go to the chosen address.
    builder
        .no_proxy()
        .redirect(redirect::Policy::none())
        .cookie_store(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| Error::Other(format!("cannot build the HTTP client: {}", chain(&e))))
}

/// Includes the error's causes; otherwise a certificate error only says "error sending request".
pub(crate) fn chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(inner) = source {
        text = format!("{text}: {inner}");
        source = inner.source();
    }
    if text.contains("InvalidContentType") {
        text.push_str(". This port may be plain HTTP; use the DSM HTTPS port (default 5001)");
    }
    if text.to_lowercase().contains("certificate") {
        text.push_str(
            ". If certificate verification failed, accept the untrusted certificate (probe: --insecure or --ca-file), but only on a trusted LAN",
        );
    }
    text
}

/// Private, loopback and link-local ranges, plus 100.64.0.0/10 used by VPNs such as Tailscale.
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
        assert!(error.to_string().contains("public address"));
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
        assert!(error.to_string().contains("blocked"), "{error}");
    }
}

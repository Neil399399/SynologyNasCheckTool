//! Resolves a QuickConnect ID to the NAS's web portal address on quickconnect.to.
//!
//! The flow follows synology-api 0.9.6 (`auth.py`); Synology does not document it.
//! The portal decrypts HTTPS and forwards it to the NAS, so Synology's server can
//! see the traffic, credentials included.

use reqwest::{Client, Response};
use serde_json::{Value, json};

use crate::dsm::{Error, Result, chain};

const GLOBAL_HOST: &str = "global.quickconnect.to";
const DOMAIN: &str = "quickconnect.to";

/// Accepts an ID or a link: `ID`, `quickconnect.to/ID`, `ID.quickconnect.to`, `ID.REGION.quickconnect.to`.
pub fn parse_id(input: &str) -> Result<String> {
    let link = input.trim().to_lowercase();
    let link = link
        .split_once("://")
        .map_or(link.as_str(), |(_, rest)| rest);
    let link = link.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = link.split_once('/').unwrap_or((link, ""));
    let id = if host == DOMAIN || host == "www.quickconnect.to" {
        path.split('/').next().unwrap_or_default()
    } else if let Some(prefix) = host.strip_suffix(".quickconnect.to") {
        prefix.split('.').next().unwrap_or_default()
    } else {
        host
    };
    if is_label(id) {
        Ok(id.to_string())
    } else {
        Err(Error::Other(format!(
            "{input} is not a QuickConnect ID or link"
        )))
    }
}

/// Opens the tunnel and returns the portal's origin. `http` must keep cookies:
/// the portal sets one that later requests need.
pub(crate) async fn open(http: &Client, id: &str) -> Result<String> {
    let info = server_info(http, id).await?;
    let control = trusted_host(&info["env"]["control_host"])?;
    let tunnel = command(http, control, "request_tunnel", id).await?;
    check(&tunnel, "request_tunnel")?;

    let origin = portal_origin(id, &tunnel)?;
    let path = tunnel["server"]["pingpong_path"]
        .as_str()
        .filter(|path| path.starts_with('/'))
        .ok_or_else(|| changed("pingpong_path"))?;
    let request = http.get(format!("{origin}{path}"));
    let request = request.header("Origin", &origin).header("Referer", &origin);
    status(request.send().await.map_err(unreachable)?)?;
    Ok(origin)
}

async fn server_info(http: &Client, id: &str) -> Result<Value> {
    let info = command(http, GLOBAL_HOST, "get_server_info", id).await?;
    if info["errno"] != 0 {
        // The ID may be registered in another region; the answer then lists its servers.
        for site in info["sites"].as_array().into_iter().flatten() {
            let site = trusted_host(site)?;
            let other = command(http, site, "get_server_info", id).await?;
            if other["errno"] == 0 {
                return Ok(other);
            }
        }
    }
    check(&info, "get_server_info")?;
    Ok(info)
}

async fn command(http: &Client, host: &str, command: &str, id: &str) -> Result<Value> {
    let body = json!([{
        "version": 1,
        "command": command,
        "id": "mainapp_https",
        "serverID": id,
        "stop_when_error": false,
        "stop_when_success": command == "request_tunnel",
        "is_gofile": false,
        "path": "",
    }]);
    let request = http.post(format!("https://{host}/Serv.php")).json(&body);
    let response = status(request.send().await.map_err(unreachable)?)?;
    let mut answer: Value = response.json().await.map_err(unreachable)?;
    Ok(answer[0].take())
}

fn check(answer: &Value, command: &str) -> Result<()> {
    if answer["errno"] == 0 {
        return Ok(());
    }
    Err(Error::Other(format!(
        "QuickConnect {command} failed: errno={} {}. Check the ID and that the NAS is online",
        answer["errno"],
        answer["errinfo"].as_str().unwrap_or_default()
    )))
}

fn portal_origin(id: &str, tunnel: &Value) -> Result<String> {
    let region = tunnel["env"]["relay_region"]
        .as_str()
        .filter(|region| is_label(region))
        .ok_or_else(|| changed("relay_region"))?;
    Ok(format!("https://{id}.{region}.{DOMAIN}"))
}

/// Only Synology's QuickConnect servers may be contacted.
fn trusted_host(host: &Value) -> Result<&str> {
    host.as_str()
        .filter(|host| {
            host.strip_suffix(DOMAIN)
                .and_then(|prefix| prefix.strip_suffix('.'))
                .is_some_and(|prefix| prefix.split('.').all(is_label))
        })
        .ok_or_else(|| changed("server name"))
}

fn is_label(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn status(response: Response) -> Result<Response> {
    if response.status().is_success() {
        return Ok(response);
    }
    Err(Error::Other(format!(
        "QuickConnect answered HTTP {}",
        response.status().as_u16()
    )))
}

fn unreachable(error: reqwest::Error) -> Error {
    Error::Other(format!(
        "cannot connect through QuickConnect: {}",
        chain(&error.without_url())
    ))
}

fn changed(field: &str) -> Error {
    Error::Other(format!(
        "QuickConnect returned no usable {field}; its protocol may have changed"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_ids_and_links() {
        for input in [
            "MyNas",
            "http://QuickConnect.to/MyNas",
            "https://quickconnect.to/mynas/",
            "quickconnect.to/mynas?x=1",
            "https://mynas.quickconnect.to",
            "https://mynas.tw3.quickconnect.to/#/signin",
        ] {
            assert_eq!(parse_id(input).unwrap(), "mynas", "{input}");
        }
        for input in [
            "",
            "quickconnect.to",
            "https://nas.example.com",
            "192.168.0.10",
        ] {
            assert!(parse_id(input).is_err(), "{input}");
        }
    }

    #[test]
    fn only_contacts_quickconnect_servers() {
        assert!(trusted_host(&json!("twc.quickconnect.to")).is_ok());
        for host in [
            "evil.com",
            "evilquickconnect.to",
            "evil.com/.quickconnect.to",
            "a@b.quickconnect.to",
        ] {
            assert!(trusted_host(&json!(host)).is_err(), "{host}");
        }
        assert!(portal_origin("mynas", &json!({"env": {"relay_region": "evil.com/"}})).is_err());
    }
}

//! The list of NAS connections and where they are stored, with encrypted passwords:
//! in PostgreSQL if `DATABASE_URL` is set, otherwise in a file.

use std::fmt;
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::types::Json;

use crate::config::LegacyNas;
use crate::dsm::{DsmClient, Error, Result, Tls};
use crate::quickconnect;

const NONCE_LEN: usize = 24;
const MAX_LEN: usize = 200;
const DATABASE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct Connection {
    pub id: u64,
    pub company: String,
    /// Site or office; may be empty.
    pub location: String,
    pub address: Address,
    pub user: String,
    pub password: Secret,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Address {
    Lan {
        host: String,
        port: u16,
        #[serde(default)]
        insecure: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ca_file: Option<PathBuf>,
    },
    Quickconnect {
        id: String,
    },
}

/// A password that cannot be printed by accident.
#[derive(Clone, PartialEq, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("***")
    }
}

/// What the web page sends when a connection is added or changed.
#[derive(Debug, Deserialize)]
pub struct Input {
    company: String,
    #[serde(default)]
    location: String,
    #[serde(rename = "type")]
    kind: Kind,
    address: String,
    port: Option<u16>,
    #[serde(default)]
    insecure: bool,
    user: String,
    /// Empty on a change means: keep the stored password.
    #[serde(default)]
    password: Option<Secret>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Lan,
    Quickconnect,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct RowError {
    pub row: usize,
    pub error: &'static str,
}

/// Why a change was refused. The web page translates these keys.
#[derive(Debug, PartialEq)]
pub enum Refusal {
    Invalid(&'static str),
    NotFound,
    /// Rows of a batch that were refused. Nothing of the batch was added.
    Rows(Vec<RowError>),
    /// The change was valid but could not be saved.
    Storage(String),
}

impl Connection {
    pub fn from_input(
        input: Input,
        id: u64,
        old: Option<&Connection>,
    ) -> std::result::Result<Self, Refusal> {
        let company = field(&input.company, "company_required")?;
        let user = field(&input.user, "user_required")?;
        let location = input.location.trim().to_string();
        if location.len() > MAX_LEN {
            return Err(Refusal::Invalid("too_long"));
        }
        let address = field(&input.address, "address_required")?;
        let mut address = match input.kind {
            Kind::Quickconnect => Address::Quickconnect {
                id: quickconnect::parse_id(&address)
                    .map_err(|_| Refusal::Invalid("quickconnect_invalid"))?,
            },
            Kind::Lan => parse_lan(&address, input.port, input.insecure)
                .ok_or(Refusal::Invalid("address_invalid"))?,
        };
        let same_target = old.is_some_and(|old| old.address.same_target(&address));
        if let (true, Some(old)) = (same_target, old) {
            address.keep_ca_file(&old.address);
        }

        let password = match (input.password.filter(|p| !p.0.is_empty()), old) {
            (Some(password), _) => password,
            // The stored password must never go to another address or account
            // without someone typing it again.
            (None, Some(old)) if same_target && old.user == user => old.password.clone(),
            (None, Some(_)) => return Err(Refusal::Invalid("password_again")),
            (None, None) => return Err(Refusal::Invalid("password_required")),
        };
        Ok(Self {
            id,
            company,
            location,
            address,
            user,
            password,
        })
    }

    /// "Company · Location", for logs.
    pub fn label(&self) -> String {
        if self.location.is_empty() {
            self.company.clone()
        } else {
            format!("{} · {}", self.company, self.location)
        }
    }

    pub async fn open(&self) -> Result<DsmClient> {
        let mut client = match &self.address {
            Address::Quickconnect { id } => DsmClient::connect_quickconnect(id).await?,
            Address::Lan {
                host,
                port,
                insecure,
                ca_file,
            } => {
                let tls = match ca_file {
                    _ if *insecure => Tls::Insecure,
                    Some(path) => Tls::CaFile(std::fs::read(path).map_err(|e| {
                        Error::Other(format!("cannot read {}: {e}", path.display()))
                    })?),
                    None => Tls::System,
                };
                DsmClient::connect(host, *port, tls).await?
            }
        };
        client.login(&self.user, &self.password.0, None).await?;
        Ok(client)
    }
}

impl Address {
    /// Same NAS, whatever the certificate settings are.
    pub fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Quickconnect { id: a }, Self::Quickconnect { id: b }) => a == b,
            (
                Self::Lan { host, port, .. },
                Self::Lan {
                    host: other_host,
                    port: other_port,
                    ..
                },
            ) => host == other_host && port == other_port,
            _ => false,
        }
    }

    fn keep_ca_file(&mut self, old: &Self) {
        if let (Self::Lan { ca_file, .. }, Self::Lan { ca_file: old, .. }) = (self, old) {
            ca_file.clone_from(old);
        }
    }
}

fn field(text: &str, missing: &'static str) -> std::result::Result<String, Refusal> {
    let text = text.trim();
    if text.is_empty() {
        Err(Refusal::Invalid(missing))
    } else if text.len() > MAX_LEN {
        Err(Refusal::Invalid("too_long"))
    } else {
        Ok(text.to_string())
    }
}

/// Accepts `host`, `host:port` or a pasted `https://host:port/`.
fn parse_lan(text: &str, port: Option<u16>, insecure: bool) -> Option<Address> {
    let text = text.to_lowercase();
    if text.starts_with("http://") {
        return None;
    }
    let text = text.strip_prefix("https://").unwrap_or(&text);
    let text = text.split('/').next()?;
    let (host, own_port) = if text.parse::<IpAddr>().is_ok() {
        (text, None)
    } else if let Some(rest) = text.strip_prefix('[') {
        let (host, rest) = rest.split_once(']')?;
        host.parse::<IpAddr>().ok()?;
        (host, rest.strip_prefix(':'))
    } else {
        match text.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (text, None),
        }
    };
    let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_');
    if host.is_empty() || !(host.parse::<IpAddr>().is_ok() || host.chars().all(valid)) {
        return None;
    }
    let port = match own_port {
        Some(text) => text.parse().ok()?,
        None => port.unwrap_or(5001),
    };
    (port > 0).then(|| Address::Lan {
        host: host.to_string(),
        port,
        insecure,
        ca_file: None,
    })
}

/// The stored connections. Their passwords are encrypted with `secret.key`, which
/// always stays a file, so the database alone does not reveal them.
pub struct Store {
    place: Place,
    cipher: XChaCha20Poly1305,
}

enum Place {
    File(PathBuf),
    Database(PgPool),
}

#[derive(Serialize, Deserialize, sqlx::FromRow)]
struct Stored {
    #[sqlx(try_from = "i64")]
    id: u64,
    company: String,
    location: String,
    #[sqlx(json)]
    address: Address,
    #[sqlx(rename = "account")]
    user: String,
    password: String,
}

impl Store {
    /// Returns the store and its connections, or `None` for them if nothing was saved yet.
    /// A list still in the file moves to the database when that is used the first time.
    pub async fn open(
        dir: &Path,
        database_url: Option<&str>,
    ) -> Result<(Self, Option<Vec<Connection>>)> {
        let fail = |path: &Path, e: String| Error::Other(format!("{}: {e}", path.display()));
        std::fs::create_dir_all(dir).map_err(|e| fail(dir, e.to_string()))?;
        let (path, key_path) = (dir.join("connections.json"), dir.join("secret.key"));
        let place = match database_url {
            Some(url) => Place::Database(connect(url).await.map_err(database_error)?),
            None => Place::File(path.clone()),
        };
        let in_database = match &place {
            Place::Database(pool) => load(pool).await.map_err(database_error)?,
            Place::File(_) => Vec::new(),
        };
        let from_file = in_database.is_empty();
        let stored = match std::fs::read_to_string(&path) {
            _ if !from_file => Some(in_database),
            Ok(text) => Some(
                serde_json::from_str::<Vec<Stored>>(&text)
                    .map_err(|e| fail(&path, e.to_string()))?,
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(fail(&path, e.to_string())),
        };
        let key = match std::fs::read_to_string(&key_path) {
            Ok(text) => BASE64
                .decode(text.trim())
                .ok()
                .filter(|key| key.len() == 32)
                .ok_or_else(|| fail(&key_path, "not a valid key".into()))?,
            // A new key could not decrypt what is already stored.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && stored.is_none() => {
                let key = XChaCha20Poly1305::generate_key(&mut OsRng).to_vec();
                write_private(&key_path, BASE64.encode(&key).as_bytes())
                    .map_err(|e| fail(&key_path, e.to_string()))?;
                key
            }
            Err(e) => return Err(fail(&key_path, e.to_string())),
        };
        let store = Self {
            cipher: XChaCha20Poly1305::new(Key::from_slice(&key)),
            place,
        };
        let connections: Option<Vec<Connection>> = stored
            .map(|list| list.into_iter().map(|item| store.decrypt(item)).collect())
            .transpose()?;
        if let (Place::Database(_), true, Some(list)) = (&store.place, from_file, &connections) {
            store.save(list).await?;
            // Renamed, so a list emptied later on is not filled again from here.
            let old = path.with_extension("moved.json");
            std::fs::rename(&path, &old).map_err(|e| fail(&path, e.to_string()))?;
            tracing::info!("moved {} connections to the database", list.len());
        }
        Ok((store, connections))
    }

    pub fn database(&self) -> Option<&PgPool> {
        match &self.place {
            Place::Database(pool) => Some(pool),
            Place::File(_) => None,
        }
    }

    pub async fn save(&self, connections: &[Connection]) -> Result<()> {
        let stored = connections
            .iter()
            .map(|connection| self.encrypt(connection))
            .collect::<Result<Vec<_>>>()?;
        let path = match &self.place {
            Place::Database(pool) => return replace(pool, &stored).await.map_err(database_error),
            Place::File(path) => path,
        };
        let text =
            serde_json::to_string_pretty(&stored).map_err(|e| Error::Other(e.to_string()))?;
        // Replaced in one step, so a crash cannot leave half a file.
        let temporary = path.with_extension("tmp");
        write_private(&temporary, text.as_bytes())
            .and_then(|()| std::fs::rename(&temporary, path))
            .map_err(|e| Error::Other(format!("cannot save {}: {e}", path.display())))
    }

    fn encrypt(&self, connection: &Connection) -> Result<Stored> {
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let sealed = self
            .cipher
            .encrypt(&nonce, connection.password.0.as_bytes())
            .map_err(|_| Error::Other("cannot encrypt a password".into()))?;
        Ok(Stored {
            id: connection.id,
            company: connection.company.clone(),
            location: connection.location.clone(),
            address: connection.address.clone(),
            user: connection.user.clone(),
            password: BASE64.encode([nonce.as_slice(), &sealed].concat()),
        })
    }

    fn decrypt(&self, item: Stored) -> Result<Connection> {
        let open = || {
            let data = BASE64.decode(&item.password).ok()?;
            let (nonce, sealed) = data.split_at_checked(NONCE_LEN)?;
            let text = self
                .cipher
                .decrypt(XNonce::from_slice(nonce), sealed)
                .ok()?;
            String::from_utf8(text).ok()
        };
        let password = open().ok_or_else(|| {
            Error::Other(format!(
                "cannot decrypt the password of \"{}\"; secret.key does not match the stored connections",
                item.company
            ))
        })?;
        Ok(Connection {
            id: item.id,
            company: item.company,
            location: item.location,
            address: item.address,
            user: item.user,
            password: Secret(password),
        })
    }
}

async fn connect(url: &str) -> sqlx::Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(DATABASE_TIMEOUT)
        .connect(url)
        .await?;
    // An older version must still start after a newer one was tried.
    let mut migrations = sqlx::migrate!();
    migrations.set_ignore_missing(true).run(&pool).await?;
    Ok(pool)
}

async fn load(pool: &PgPool) -> sqlx::Result<Vec<Stored>> {
    sqlx::query_as(
        "SELECT id, company, location, address, account, password FROM nas_connections ORDER BY id",
    )
    .fetch_all(pool)
    .await
}

/// All or nothing, like replacing the file.
async fn replace(pool: &PgPool, stored: &[Stored]) -> sqlx::Result<()> {
    let mut transaction = pool.begin().await?;
    sqlx::query("DELETE FROM nas_connections")
        .execute(&mut *transaction)
        .await?;
    for item in stored {
        sqlx::query(
            "INSERT INTO nas_connections (id, company, location, address, account, password)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(item.id as i64)
        .bind(&item.company)
        .bind(&item.location)
        .bind(Json(&item.address))
        .bind(&item.user)
        .bind(&item.password)
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await
}

fn database_error(error: sqlx::Error) -> Error {
    Error::Other(format!("database: {error}"))
}

fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(data)?;
    file.sync_all()
}

/// Turns the `[[nas]]` entries of the first version into connections. Unusable
/// entries are skipped, they can be added on the web page instead.
pub fn import(entries: &[LegacyNas]) -> Vec<Connection> {
    let mut connections = Vec::new();
    for nas in entries {
        match import_one(nas, connections.len() as u64 + 1) {
            Ok(connection) => connections.push(connection),
            Err(error) => tracing::warn!("cannot import [[nas]] \"{}\": {error}", nas.name),
        }
    }
    connections
}

fn import_one(nas: &LegacyNas, id: u64) -> Result<Connection> {
    let fail = Error::Other;
    let password = std::env::var(&nas.password_env)
        .ok()
        .filter(|password| !password.is_empty())
        .ok_or_else(|| fail(format!("{} is not set", nas.password_env)))?;
    let mut address = match (&nas.host, &nas.quickconnect) {
        (Some(host), None) => parse_lan(host, nas.port, nas.insecure)
            .ok_or_else(|| fail("host is not a valid address".into()))?,
        (None, Some(id)) => Address::Quickconnect {
            id: quickconnect::parse_id(id)?,
        },
        _ => return Err(fail("set exactly one of host and quickconnect".into())),
    };
    if let Address::Lan { ca_file, .. } = &mut address {
        ca_file.clone_from(&nas.ca_file);
    }
    Ok(Connection {
        id,
        company: nas.name.clone(),
        location: String::new(),
        address,
        user: nas.user.clone(),
        password: Secret(password),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{Value, json};

    pub(crate) fn input(changes: Value) -> Input {
        let mut value = json!({"company": "ACME", "location": "Taipei", "type": "lan",
            "address": "192.168.0.10", "port": 5899, "user": "u", "password": "p&ss"});
        for (key, change) in changes.as_object().unwrap() {
            value[key] = change.clone();
        }
        serde_json::from_value(value).unwrap()
    }

    pub(crate) fn connection() -> Connection {
        Connection::from_input(input(json!({})), 1, None).unwrap()
    }

    pub(crate) fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nas-check-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn accepts_pasted_addresses() {
        let parse = |text: &str| match parse_lan(text, Some(5001), false) {
            Some(Address::Lan { host, port, .. }) => Some((host, port)),
            _ => None,
        };
        let expect = |host: &str, port| Some((host.to_string(), port));
        assert_eq!(parse("192.168.0.10"), expect("192.168.0.10", 5001));
        assert_eq!(parse("192.168.0.10:5899"), expect("192.168.0.10", 5899));
        assert_eq!(
            parse("https://NAS.local:5899/#/signin"),
            expect("nas.local", 5899)
        );
        assert_eq!(parse("fd00::1"), expect("fd00::1", 5001));
        assert_eq!(parse("[fd00::1]:5899"), expect("fd00::1", 5899));
        for text in [
            "http://192.168.0.10:5000",
            "a b",
            "u@host",
            "host:x",
            "host:0",
            ":5001",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn stored_password_never_follows_a_new_address_or_account() {
        let old = connection();
        let change = |changes: Value| Connection::from_input(input(changes), 1, Some(&old));
        let kept = change(json!({"password": "", "company": "New", "insecure": true})).unwrap();
        assert_eq!(kept.password, old.password);
        for changes in [
            json!({"password": "", "address": "192.168.0.11"}),
            json!({"password": "", "port": 5001}),
            json!({"password": null, "user": "other"}),
            json!({"password": "", "type": "quickconnect", "address": "acme"}),
        ] {
            let refusal = change(changes).err();
            assert_eq!(refusal, Some(Refusal::Invalid("password_again")));
        }
    }

    #[test]
    fn required_fields() {
        for (changes, reason) in [
            (json!({"company": " "}), "company_required"),
            (json!({"user": ""}), "user_required"),
            (json!({"address": ""}), "address_required"),
            (json!({"password": ""}), "password_required"),
            (json!({"type": "quickconnect"}), "quickconnect_invalid"),
        ] {
            let refusal = Connection::from_input(input(changes), 1, None).err();
            assert_eq!(refusal, Some(Refusal::Invalid(reason)));
        }
    }

    #[tokio::test]
    async fn passwords_are_encrypted_on_disk() {
        let dir = temp_dir("store");
        let (store, saved) = Store::open(&dir, None).await.unwrap();
        assert!(saved.is_none());
        store.save(&[connection()]).await.unwrap();
        let text = std::fs::read_to_string(dir.join("connections.json")).unwrap();
        assert!(text.contains("ACME") && !text.contains("p&ss"), "{text}");
        let saved = Store::open(&dir, None).await.unwrap().1.unwrap();
        assert_eq!(saved[0].password.0, "p&ss");
        // A lost key must be reported, not replaced.
        std::fs::remove_file(dir.join("secret.key")).unwrap();
        assert!(Store::open(&dir, None).await.is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Needs an empty database: `TEST_DATABASE_URL=... cargo test -- --ignored`
    #[tokio::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn the_file_moves_to_the_database() {
        let url = std::env::var("TEST_DATABASE_URL").unwrap();
        let dir = temp_dir("database");
        let open = || Store::open(&dir, Some(&url));
        let (file, _) = Store::open(&dir, None).await.unwrap();
        file.save(&[connection()]).await.unwrap();

        let (store, moved) = open().await.unwrap();
        assert_eq!(moved.unwrap()[0].password.0, "p&ss");
        assert!(!dir.join("connections.json").exists());
        let Place::Database(pool) = &store.place else {
            panic!("not in the database")
        };
        let rows = load(pool).await.unwrap();
        assert!(rows.len() == 1 && !rows[0].password.contains("p&ss"));

        let quickconnect = input(json!({"type": "quickconnect", "address": "acme"}));
        let second = Connection::from_input(quickconnect, 7, None).unwrap();
        store.save(&[connection(), second.clone()]).await.unwrap();
        let saved = open().await.unwrap().1.unwrap();
        assert_eq!(saved.len(), 2);
        assert!(saved[1].id == 7 && saved[1].address == second.address);

        // A failed save keeps the old rows.
        assert!(store.save(&[second.clone(), second]).await.is_err());
        assert_eq!(load(pool).await.unwrap().len(), 2);
        // A lost key must be reported, not replaced.
        std::fs::remove_file(dir.join("secret.key")).unwrap();
        assert!(open().await.is_err());
        store.save(&[]).await.unwrap();
        assert!(open().await.unwrap().1.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn secrets_are_not_printed() {
        assert!(!format!("{:?}", input(json!({}))).contains("p&ss"));
    }
}

//! Login with an account in the database. Without a database there are no accounts,
//! and only the computer that runs the server may change anything.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use argon2::password_hash::rand_core::{OsRng, RngCore};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Argon2, password_hash};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::postgres::{PgConnection, PgPool};
use tokio::sync::Semaphore;

pub const SESSION_DAYS: i32 = 7;
const MAX_FAILURES: u32 = 10;
const FAILURE_WINDOW: Duration = Duration::from_secs(15 * 60);
const MAX_LEN: usize = 200;
const MIN_PASSWORD: usize = 8;

/// Checked for unknown names, so the answer takes as long as for a wrong password.
static NO_ACCOUNT: LazyLock<String> = LazyLock::new(|| hash("nobody").unwrap_or_default());

pub struct Auth {
    pool: Option<PgPool>,
    /// Failed logins per computer since the first one in the window.
    failures: Mutex<HashMap<IpAddr, (u32, Instant)>>,
    /// Hashing is slow and takes memory on purpose, so only a few run at once.
    hashing: Semaphore,
}

#[derive(Deserialize)]
pub struct Credentials {
    name: String,
    password: String,
}

/// Admins may change NAS connections and accounts, maintainers may only look and
/// start a check.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum Role {
    Admin,
    Maintainer,
}

#[derive(Clone, Debug, Serialize, sqlx::FromRow)]
pub struct Account {
    pub id: i64,
    pub name: String,
    pub role: Role,
}

#[derive(Deserialize)]
pub struct NewAccount {
    name: String,
    password: String,
    role: Role,
}

#[derive(Deserialize)]
pub struct AccountChange {
    role: Role,
    /// Empty means: keep the current one.
    #[serde(default)]
    password: String,
}

#[derive(Deserialize)]
pub struct PasswordChange {
    current: String,
    password: String,
}

#[derive(Debug, thiserror::Error)]
pub enum Refusal {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("too many failed logins")]
    TooMany,
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
    #[error("password hash: {0}")]
    Hash(#[from] password_hash::Error),
}

type Result<T> = std::result::Result<T, Refusal>;

impl Auth {
    pub fn new(pool: Option<PgPool>) -> Self {
        Self {
            pool,
            failures: Mutex::default(),
            hashing: Semaphore::new(2),
        }
    }

    /// Whether a login is needed at all.
    pub fn enabled(&self) -> bool {
        self.pool.is_some()
    }

    fn pool(&self) -> Result<&PgPool> {
        self.pool.as_ref().ok_or(Refusal::Invalid("login_disabled"))
    }

    pub async fn has_account(&self) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT FROM accounts)";
        Ok(sqlx::query_scalar(sql).fetch_one(self.pool()?).await?)
    }

    /// The account a session belongs to.
    pub async fn account(&self, token: &str) -> Result<Option<Account>> {
        let sql = "SELECT id, name, role FROM sessions JOIN accounts ON accounts.id = account_id
                   WHERE token = $1 AND expires_at > now()";
        let account = sqlx::query_as(sql).bind(digest(token));
        Ok(account.fetch_optional(self.pool()?).await?)
    }

    pub async fn accounts(&self) -> Result<Vec<Account>> {
        let sql = "SELECT id, name, role FROM accounts ORDER BY lower(name)";
        Ok(sqlx::query_as(sql).fetch_all(self.pool()?).await?)
    }

    pub async fn add(&self, input: NewAccount) -> Result<()> {
        let name = valid_name(&input.name)?;
        let hash = self.new_hash(input.password).await?;
        let added = sqlx::query(
            "INSERT INTO accounts (name, password, role) VALUES ($1, $2, $3)
             ON CONFLICT (lower(name)) DO NOTHING",
        )
        .bind(name)
        .bind(hash)
        .bind(input.role)
        .execute(self.pool()?)
        .await?;
        if added.rows_affected() == 0 {
            return Err(Refusal::Invalid("name_used"));
        }
        Ok(())
    }

    /// Changes the role and, if one is given, the password. A new password ends the
    /// sessions of that account.
    pub async fn update(&self, id: i64, input: AccountChange) -> Result<()> {
        let hash = match input.password.is_empty() {
            true => None,
            false => Some(self.new_hash(input.password).await?),
        };
        let mut transaction = self.pool()?.begin().await?;
        lock(&mut transaction).await?;
        let changed = sqlx::query("UPDATE accounts SET role = $2 WHERE id = $1")
            .bind(id)
            .bind(input.role)
            .execute(&mut *transaction)
            .await?;
        if changed.rows_affected() == 0 {
            return Err(Refusal::Invalid("account_gone"));
        }
        keep_an_admin(&mut transaction).await?;
        if let Some(hash) = hash {
            set_password(&mut transaction, id, &hash, None).await?;
        }
        Ok(transaction.commit().await?)
    }

    pub async fn remove(&self, id: i64) -> Result<()> {
        let mut transaction = self.pool()?.begin().await?;
        lock(&mut transaction).await?;
        let removed = sqlx::query("DELETE FROM accounts WHERE id = $1")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        if removed.rows_affected() == 0 {
            return Err(Refusal::Invalid("account_gone"));
        }
        keep_an_admin(&mut transaction).await?;
        Ok(transaction.commit().await?)
    }

    /// For the person's own password. Ends their other sessions, but not this one.
    pub async fn change_password(
        &self,
        account: &Account,
        token: &str,
        input: PasswordChange,
        peer: IpAddr,
    ) -> Result<()> {
        let current = Credentials {
            name: account.name.clone(),
            password: input.current,
        };
        match self.check(current, peer).await {
            Err(Refusal::Invalid("login_failed")) => {
                return Err(Refusal::Invalid("current_password_wrong"));
            }
            other => other?,
        };
        let hash = self.new_hash(input.password).await?;
        let mut transaction = self.pool()?.begin().await?;
        set_password(&mut transaction, account.id, &hash, Some(token)).await?;
        Ok(transaction.commit().await?)
    }

    async fn new_hash(&self, password: String) -> Result<String> {
        if password.len() > MAX_LEN {
            return Err(Refusal::Invalid("too_long"));
        }
        if password.chars().count() < MIN_PASSWORD {
            return Err(Refusal::Invalid("password_short"));
        }
        self.hashed(move || hash(&password)).await
    }

    /// Creates the first account, an admin. Further calls are refused.
    pub async fn create_first(&self, input: Credentials) -> Result<()> {
        let name = valid_name(&input.name)?;
        let hash = self.new_hash(input.password).await?;
        let mut transaction = self.pool()?.begin().await?;
        // Two requests at once must not both find the table empty.
        lock(&mut transaction).await?;
        let created = sqlx::query(
            "INSERT INTO accounts (name, password, role)
             SELECT $1, $2, 'admin' WHERE NOT EXISTS (SELECT FROM accounts)",
        )
        .bind(name)
        .bind(hash)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        if created.rows_affected() == 0 {
            return Err(Refusal::Invalid("account_exists"));
        }
        Ok(())
    }

    /// Returns the token of a new session.
    pub async fn login(&self, input: Credentials, peer: IpAddr) -> Result<String> {
        let id = self.check(input, peer).await?;
        let pool = self.pool()?;
        let mut token = [0; 32];
        OsRng.fill_bytes(&mut token);
        let token = URL_SAFE_NO_PAD.encode(token);
        sqlx::query("DELETE FROM sessions WHERE expires_at <= now()")
            .execute(pool)
            .await?;
        sqlx::query(
            "INSERT INTO sessions (token, account_id, expires_at)
             VALUES ($1, $2, now() + make_interval(days => $3))",
        )
        .bind(digest(&token))
        .bind(id)
        .bind(SESSION_DAYS)
        .execute(pool)
        .await?;
        Ok(token)
    }

    /// Returns the id of the account if the password is right.
    async fn check(&self, input: Credentials, peer: IpAddr) -> Result<i64> {
        let pool = self.pool()?;
        if input.name.len() > MAX_LEN || input.password.len() > MAX_LEN {
            return Err(Refusal::Invalid("login_failed"));
        }
        // Counted before the check, so many attempts at once do not get around it.
        self.count_attempt(peer)?;
        let sql = "SELECT id, password FROM accounts WHERE lower(name) = lower($1)";
        let account: Option<(i64, String)> = sqlx::query_as(sql)
            .bind(input.name.trim())
            .fetch_optional(pool)
            .await?;
        let (id, stored) = account.map_or((None, NO_ACCOUNT.clone()), |(id, p)| (Some(id), p));
        let valid = self
            .hashed(move || {
                let stored = PasswordHash::new(&stored)?;
                match Argon2::default().verify_password(input.password.as_bytes(), &stored) {
                    Ok(()) => Ok(true),
                    Err(password_hash::Error::Password) => Ok(false),
                    Err(error) => Err(error),
                }
            })
            .await?;
        let Some(id) = id.filter(|_| valid) else {
            return Err(Refusal::Invalid("login_failed"));
        };
        self.failures().remove(&peer);
        Ok(id)
    }

    pub async fn logout(&self, token: &str) -> Result<()> {
        sqlx::query("DELETE FROM sessions WHERE token = $1")
            .bind(digest(token))
            .execute(self.pool()?)
            .await?;
        Ok(())
    }

    fn count_attempt(&self, peer: IpAddr) -> Result<()> {
        let mut failures = self.failures();
        failures.retain(|_, (_, first)| first.elapsed() < FAILURE_WINDOW);
        let (count, _) = failures.entry(peer).or_insert((0, Instant::now()));
        if *count >= MAX_FAILURES {
            return Err(Refusal::TooMany);
        }
        *count += 1;
        Ok(())
    }

    fn failures(&self) -> std::sync::MutexGuard<'_, HashMap<IpAddr, (u32, Instant)>> {
        self.failures.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn hashed<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> password_hash::Result<T> + Send + 'static,
    ) -> Result<T> {
        let _permit = self.hashing.acquire().await;
        let result = tokio::task::spawn_blocking(work).await;
        Ok(result.unwrap_or(Err(password_hash::Error::Crypto))?)
    }
}

fn valid_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        Err(Refusal::Invalid("user_required"))
    } else if name.len() > MAX_LEN {
        Err(Refusal::Invalid("too_long"))
    } else {
        Ok(name.to_string())
    }
}

/// Lets only one change of the accounts run at a time.
async fn lock(connection: &mut PgConnection) -> Result<()> {
    sqlx::query("LOCK TABLE accounts IN EXCLUSIVE MODE")
        .execute(connection)
        .await?;
    Ok(())
}

/// Without an admin, nobody could manage the accounts any more.
async fn keep_an_admin(connection: &mut PgConnection) -> Result<()> {
    let sql = "SELECT EXISTS (SELECT FROM accounts WHERE role = 'admin')";
    let left: bool = sqlx::query_scalar(sql).fetch_one(connection).await?;
    left.then_some(()).ok_or(Refusal::Invalid("last_admin"))
}

/// Ends all sessions of the account, except the one of `keep`.
async fn set_password(
    connection: &mut PgConnection,
    id: i64,
    hash: &str,
    keep: Option<&str>,
) -> Result<()> {
    sqlx::query("UPDATE accounts SET password = $2 WHERE id = $1")
        .bind(id)
        .bind(hash)
        .execute(&mut *connection)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE account_id = $1 AND token IS DISTINCT FROM $2")
        .bind(id)
        .bind(keep.map(digest))
        .execute(connection)
        .await?;
    Ok(())
}

fn hash(password: &str) -> password_hash::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    let hash = Argon2::default().hash_password(password.as_bytes(), &salt)?;
    Ok(hash.to_string())
}

fn digest(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_failures_are_stopped_per_computer() {
        let auth = Auth::new(None);
        let (a, b) = ([192, 168, 0, 2].into(), [192, 168, 0, 3].into());
        for _ in 0..MAX_FAILURES {
            auth.count_attempt(a).unwrap();
        }
        assert!(matches!(auth.count_attempt(a), Err(Refusal::TooMany)));
        auth.count_attempt(b).unwrap();
    }
}

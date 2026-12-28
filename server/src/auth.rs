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
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::postgres::PgPool;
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

    /// The name of the account a session belongs to.
    pub async fn account(&self, token: &str) -> Result<Option<String>> {
        let sql = "SELECT name FROM sessions JOIN accounts ON accounts.id = account_id
                   WHERE token = $1 AND expires_at > now()";
        let name = sqlx::query_scalar(sql).bind(digest(token));
        Ok(name.fetch_optional(self.pool()?).await?)
    }

    /// Creates the first account. Further calls are refused.
    pub async fn create_first(&self, input: Credentials) -> Result<()> {
        let name = input.name.trim().to_string();
        if name.is_empty() {
            return Err(Refusal::Invalid("user_required"));
        }
        if name.len() > MAX_LEN || input.password.len() > MAX_LEN {
            return Err(Refusal::Invalid("too_long"));
        }
        if input.password.chars().count() < MIN_PASSWORD {
            return Err(Refusal::Invalid("password_short"));
        }
        let hash = self.hashed(move || hash(&input.password)).await?;
        let mut transaction = self.pool()?.begin().await?;
        // Two requests at once must not both find the table empty.
        sqlx::query("LOCK TABLE accounts IN EXCLUSIVE MODE")
            .execute(&mut *transaction)
            .await?;
        let created = sqlx::query(
            "INSERT INTO accounts (name, password)
             SELECT $1, $2 WHERE NOT EXISTS (SELECT FROM accounts)",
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

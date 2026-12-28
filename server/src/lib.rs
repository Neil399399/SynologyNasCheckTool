//! Reads backup and hardware status from Synology NAS. Shared by the probe and the server.

pub mod auth;
pub mod backup;
pub mod collector;
pub mod config;
pub mod connections;
pub mod dsm;
pub mod hardware;
pub mod quickconnect;
pub mod redact;
pub mod status;

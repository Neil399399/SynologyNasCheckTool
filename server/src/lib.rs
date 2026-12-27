//! Reads backup status from Synology NAS. Shared by the probe and the future server.

pub mod backup;
pub mod collector;
pub mod config;
pub mod connections;
pub mod dsm;
pub mod quickconnect;
pub mod redact;
pub mod status;

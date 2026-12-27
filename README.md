# SynologyNasCheckTool

Check Synology Nas Status and backup in one web

The goal is one web page showing the backup status of several Synology NAS (Hyper Backup and Active Backup for Business).
The backend is written in Rust. So far there is only the first step: `probe`, a read-only program that confirms DSM returns usable data. The future server will reuse its reading modules.

## Read-only probe

Requires the current stable [Rust](https://rustup.rs). Run it on a computer that can reach the NAS over the LAN or a VPN:

```
cargo run --bin probe -- --host 192.168.1.10 --port 5001 --user ACCOUNT --json probe-nas1.json
```

It prompts for the password. You can also set `NAS_HOST`, `NAS_USER` and `NAS_PASSWORD`.

- **Port**: must be the DSM HTTPS port (default 5001). HTTP is not supported.
- **Account**: the Hyper Backup API only answers members of the administrators group. Use a dedicated account that is denied access to all shared folders.
- **2-step verification**: add `--otp` if the account uses it.
- **Self-signed certificate**: pass it with `--ca-file nas.pem`, or skip verification with `--insecure` on a trusted LAN.
- **ABB history**: reads the last 90 days by default; change it with `--days`.

### QuickConnect

For a NAS that is not reachable over the LAN or a VPN, use its QuickConnect ID or link instead of `--host` and `--port`:

```
cargo run --bin probe -- --quickconnect https://quickconnect.to/ID --user ACCOUNT --json probe-nas2.json
```

The connection goes through Synology's QuickConnect portal. The portal decrypts HTTPS before forwarding it to the NAS, so Synology's servers can see the traffic, including the password.
QuickConnect must be enabled on the NAS with DSM allowed as a QuickConnect application. The connection flow is undocumented and may change.

### Safety

The probe only sends the queries listed in `READ_ONLY_CALLS` in `src/dsm.rs`, plus login and logout, which DSM records in its log.
With `--host`, it stops if the host resolves to a public address. It never retries a wrong password, to avoid triggering auto block.

`--json` masks passwords, tokens, accounts and device IPs but keeps task and device names, so review the file before sharing it.

Exit codes: `0` everything was read, `1` something could not be read, `2` bad arguments, connection failure or login failure.

## Comparing with DSM

The status codes come from community projects, not official documentation, so check each item:

1. Does each task's "Result" or "Last result" match DSM?
2. Does the "Last success" time match? Hyper Backup times are NAS local time; ABB times use the time zone of the computer running the probe.
3. Does each ABB device's result match the task details, especially failures and partial successes?
4. For "Unknown", note the raw codes and the text DSM shows at that moment.

## Tests

```
cargo test
```

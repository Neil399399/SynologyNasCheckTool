# SynologyNasCheckTool

Check Synology Nas Status and backup in one web

One web page showing the backup status of several Synology NAS: Hyper Backup and Active Backup for Business (ABB).

- `server/`: Rust backend. Reads every NAS on a schedule, serves the API and the built web page. Also contains `probe`, a command line check of a single NAS.
- `web/`: Next.js frontend in the style of [Hephaestus](https://github.com/Neil399399/Hephaestus).

The server only reads. It never starts, stops or changes a backup.

## Quick start

Requires the current stable [Rust](https://rustup.rs), Node.js 20+ and Yarn.

### 1. Configure

```
cd server
cp config.example.toml config.toml
cp .env.example .env
```

List your NAS in `config.toml` and put the passwords in `.env`. Both files are ignored by git. Remove the example entries you do not use.

- **Account**: the Hyper Backup API only answers members of the administrators group. Use a dedicated account that is denied access to all shared folders. Accounts with 2-step verification do not work, because nobody is there to type the code.
- **Port**: must be the DSM HTTPS port (default 5001).
- **QuickConnect**: use `quickconnect` instead of `host` for a NAS you cannot reach over the LAN or a VPN. Synology's portal decrypts HTTPS before forwarding it, so its servers can see the traffic, including the password.

### 2. Build the web page

```
cd web
yarn install
yarn build
```

### 3. Run

```
cd server
cargo run --release
```

Open http://127.0.0.1:8091. **There is no login yet**, so the server only listens on this computer unless you change `listen`.

## How the status is decided

The worst tasks come first:

| Status | Meaning |
|---|---|
| Failed | The last run failed, or the backup destination has a problem |
| Cannot read | The NAS or package could not be read, so the last known result is not trusted |
| Overdue | No success within the limit in `overdue_hours` |
| Partial | Partial success, or a device in the task failed |
| Attention | Canceled, suspended or nothing was backed up |
| Unknown | A status code that is not recognized, or no information about the last success |
| Running, Normal | |

- Tasks without a next run time (started by hand or by an event) use the `manual` limit, the others `scheduled`. Single tasks can have their own limit.
- Hyper Backup reports times without a time zone. The server assumes the NAS is in the same time zone as itself.
- If a NAS refuses the login, scheduled reads of it pause until you press "Check now" or restart, to avoid triggering auto block.
- Results are kept in memory only; after a restart every NAS is read again.

These are internal DSM APIs. The status codes come from community projects, not official documentation, and may change with a DSM upgrade.

## Development

Run the server, then the frontend with hot reload on http://127.0.0.1:3001:

```
cd web
yarn dev
```

Checks: `cargo test` and `cargo clippy --all-targets` in `server/`, `yarn lint` and `yarn build` in `web/`.

## Probe a single NAS

`probe` reads one NAS and prints everything with raw status codes, for comparing with DSM:

```
cd server
cargo run --bin probe -- --host 192.168.1.10 --port 5001 --user ACCOUNT --json probe-nas1.json
cargo run --bin probe -- --quickconnect https://quickconnect.to/ID --user ACCOUNT --json probe-nas2.json
```

It prompts for the password. Useful options: `--insecure` or `--ca-file` for a self-signed certificate, `--otp` for 2-step verification, `--days` for the ABB history. `--json` masks passwords, tokens, accounts and device IPs but keeps task and device names, so review the file before sharing it.

Exit codes: `0` everything was read, `1` something could not be read, `2` bad arguments, connection failure or login failure.

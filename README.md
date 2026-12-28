# SynologyNasCheckTool

Check Synology Nas Status and backup in one web

One web page showing the backup status of several Synology NAS: Hyper Backup and Active Backup for Business (ABB). It also shows the state of each NAS itself: disks, storage pools, volumes, temperature, CPU and memory.

- `server/`: Rust backend. Reads every NAS on a schedule, serves the API and the built web page. Also contains `probe`, a command line check of a single NAS.
- `web/`: Next.js frontend in the style of [Hephaestus](https://github.com/Neil399399/Hephaestus).

The server only reads. It never starts, stops or changes a backup.

## Quick start

Requires the current stable [Rust](https://rustup.rs), Node.js 20+ and Yarn.

### 1. Build the web page

```
cd web
yarn install
yarn build
```

### 2. Run

```
cd server
cargo run --release
```

Open http://127.0.0.1:8091. By default the server only listens on this computer and has no login.

To let the local network view it, set `listen = "0.0.0.0:8091"` in `server/config.toml` and allow the port in the firewall. Other computers open it by IP address. Without a login they can view and press "Check now", but connections can only be changed on the computer that runs the server, through `localhost`. Requests from public addresses are always refused. Do not put a reverse proxy in front of it: every visitor would look like this computer.

The [login](#login) needs PostgreSQL. The dashboard uses plain HTTP, so passwords typed on another computer cross the network unencrypted.

### 3. Add your NAS

Open "NAS connections" and add each NAS with its company, location, address, account and password. It is read right after saving.

To add many at once, use "Add several" and paste rows copied from a spreadsheet, with the columns company, location, address, account and password. If a row is refused, none are added until it is corrected.

- **Account**: the Hyper Backup API only answers members of the administrators group. Use a dedicated account that is denied access to all shared folders. Accounts with 2-step verification do not work, because nobody is there to type the code.
- **QuickConnect**: for a NAS you cannot reach directly. Synology's portal decrypts HTTPS before forwarding it, so its servers can see the traffic, including the password.
- **IP address**: for a NAS you can reach directly, in the LAN, through a VPN or at a fixed public IP. Needs the DSM HTTPS port (default 5001). Over the internet, prefer a host name its certificate is valid for, such as a Synology DDNS name. If you accept an untrusted certificate there, someone in between could pose as the NAS and read the password.

### Where connections are stored

By default `server/data/connections.json` holds the connections with encrypted passwords, `server/data/secret.key` the key. Both are ignored by git. The encryption protects a leaked list; anyone who also has the key can decrypt the passwords, so keep the `data` folder private. Back up the list and the key together, one is useless without the other.

To keep the connections in PostgreSQL instead, create an empty database and set its address in `server/.env`:

```
DATABASE_URL=postgres://nastool:PASSWORD@localhost:5432/nastool
```

The server creates its table at the start and moves an existing `connections.json` there. The key stays in `server/data/secret.key`. The connection to PostgreSQL is not encrypted, so use a database on the same computer.

Backup results are not stored in either case.

### Login

With `DATABASE_URL` set, nothing can be viewed or changed without logging in. Open the dashboard through `localhost` on the computer that runs the server to create the first account; other computers cannot do that. It is an admin.

- **Admins** can also change NAS connections and add, change or remove accounts on the "Accounts" page.
- **Maintainers** can view the status and NAS connections and start a check, but change nothing except their own password.

A login lasts 7 days. After 10 failed logins within 15 minutes, a computer has to wait. If a password is lost, an admin can set a new one. If no admin can log in, run `DELETE FROM accounts` in the database and create the accounts again. NAS connections are kept.

### Other settings

Overdue limits, the volume limit, the check interval and the listen address have defaults. To change them, copy `server/config.example.toml` to `server/config.toml`.

If your `config.toml` still has `[[nas]]` entries from the first version, they are imported at the first start, using the passwords in `.env`. After that you can delete those entries and `.env`. Limits per NAS no longer exist; use `[task_overdue_hours]`.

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
- If a NAS refuses the login, scheduled reads of it pause until you edit the connection, press "Check now" or restart, to avoid triggering auto block.
- Backup results are kept in memory only; after a restart every NAS is read again.

### NAS that are off

A NAS that does not answer is shown as "Off" instead of "Cannot read" if the power schedule read from it says it should be off now. It then has 15 minutes to start before it counts as unreadable. This needs one successful check since the server started, and the NAS and the server in the same time zone. Its tasks keep their last status and can still become overdue.

### NAS health

- A disk, storage pool or volume is only "Healthy" if DSM reports a known healthy code. An unrecognized code shows as "Unknown" with its raw text.
- Bad sectors over the limit, low remaining life and high temperature follow DSM's own judgement.
- A volume needs attention when it is `volume_full_percent` full (default 90).
- CPU and memory are the values at the moment of the last check, not an average.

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

/** Mirrors `server/src/status.rs` and `server/src/collector.rs`. Times are epoch seconds. */
export type Health =
  | "failed"
  | "stale"
  | "overdue"
  | "partial"
  | "warning"
  | "unknown"
  | "running"
  | "ok";

export type Outcome =
  | "success"
  | "partial"
  | "failed"
  | "destination_error"
  | "canceled"
  | "suspended"
  | "no_backup"
  | "never_run"
  | "running"
  | "checking"
  | "unknown";

export interface BackupDevice {
  name: string;
  outcome: Outcome | null;
  raw_code: number | null;
  last_success: number | null;
}

export interface BackupTask {
  id: string;
  nas_id: number;
  company: string;
  location: string;
  source: "hyper_backup" | "active_backup";
  name: string;
  kind: string | null;
  health: Health;
  outcome: Outcome;
  raw_code: string;
  overdue: boolean;
  overdue_limit_hours: number;
  scheduled: boolean;
  last_success: number | null;
  last_success_known: boolean;
  last_run: number | null;
  next_run: number | null;
  devices: BackupDevice[];
  messages: string[];
}

export interface PackageStatus {
  state: "read" | "failed" | "not_installed" | "pending";
  error: string | null;
  warnings: string[];
}

/** Mirrors `server/src/hardware.rs`. */
export type Level = "critical" | "warning" | "unknown" | "busy" | "ok";

export interface Space {
  id: string;
  number: number | null;
  level: Level;
  codes: string[];
  raid: string | null;
  total: number | null;
  used: number | null;
  full: boolean;
}

export interface Disk {
  id: string;
  name: string;
  model: string;
  ssd: boolean;
  size: number | null;
  temperature: number | null;
  remaining_life: number | null;
  level: Level;
  codes: string[];
  too_many_bad_sectors: boolean;
  life_too_low: boolean;
}

export interface PowerTask {
  /** Turns the NAS on, otherwise off. */
  on: boolean;
  enabled: boolean;
  hour: number;
  minute: number;
  /** 0 is Sunday. */
  weekdays: number[];
}

export interface HardwareDetails {
  level: Level;
  model: string | null;
  dsm_version: string | null;
  temperature: number | null;
  temperature_warning: boolean;
  uptime_seconds: number | null;
  cpu_percent: number | null;
  memory_percent: number | null;
  system_codes: string[];
  volumes: Space[];
  pools: Space[];
  disks: Disk[];
  /** Null if it could not be read. Missing until the server is updated. */
  power_schedule?: PowerTask[] | null;
}

export interface HardwareStatus extends PackageStatus {
  stale: boolean;
  read_at: number | null;
  details: HardwareDetails | null;
}

export type Address =
  | { type: "lan"; host: string; port: number; insecure: boolean }
  | { type: "quickconnect"; id: string };

/** Sent to add or change a connection. The server never sends a password back. */
export interface ConnectionInput {
  company: string;
  location: string;
  type: Address["type"];
  address: string;
  port: number;
  insecure: boolean;
  user: string;
  /** Empty keeps the stored password. */
  password: string;
}

export interface NasStatus {
  id: number;
  company: string;
  location: string;
  address: Address;
  user: string;
  /** "powered_off": silent because its own power schedule turned it off. */
  state: "ok" | "partial" | "unreachable" | "powered_off" | "pending";
  collecting: boolean;
  login_rejected: boolean;
  error: string | null;
  checked_at: number | null;
  hyper_backup: PackageStatus;
  active_backup: PackageStatus;
  hardware: HardwareStatus;
}

export interface Overview {
  generated_at: number;
  interval_minutes: number;
  can_edit: boolean;
  nas: NasStatus[];
  tasks: BackupTask[];
}

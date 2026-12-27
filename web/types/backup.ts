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
  state: "ok" | "partial" | "unreachable" | "pending";
  collecting: boolean;
  login_rejected: boolean;
  error: string | null;
  checked_at: number | null;
  hyper_backup: PackageStatus;
  active_backup: PackageStatus;
}

export interface Overview {
  generated_at: number;
  interval_minutes: number;
  can_edit: boolean;
  nas: NasStatus[];
  tasks: BackupTask[];
}

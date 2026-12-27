import { type BadgeTone } from "@/components/status-badge";
import { Health, NasStatus, Outcome } from "@/types/backup";

export const HEALTH_TONE: Record<Health, BadgeTone> = {
  failed: "red",
  stale: "red",
  overdue: "red",
  partial: "amber",
  warning: "amber",
  unknown: "amber",
  running: "blue",
  ok: "green",
};

export const OUTCOME_TONE: Record<Outcome, BadgeTone> = {
  success: "green",
  partial: "amber",
  failed: "red",
  destination_error: "red",
  canceled: "amber",
  suspended: "amber",
  no_backup: "amber",
  never_run: "gray",
  running: "blue",
  checking: "blue",
  unknown: "gray",
};

export const NAS_TONE: Record<NasStatus["state"], BadgeTone> = {
  ok: "green",
  partial: "amber",
  unreachable: "red",
  pending: "gray",
};

export const isAbnormal = (health: Health) => HEALTH_TONE[health] === "red";
export const needsAttention = (health: Health) =>
  HEALTH_TONE[health] === "amber";

/** Everything that went wrong with a NAS, for people to read. */
export function nasProblems(nas: NasStatus, t: (key: string) => string) {
  const packages = [nas.hyper_backup, nas.active_backup];

  return [
    nas.error,
    nas.login_rejected && t("login_rejected"),
    // Package details are old news while the whole NAS is unreachable.
    ...(nas.error ? [] : packages.flatMap((p) => [p.error, ...p.warnings])),
  ].filter(Boolean);
}

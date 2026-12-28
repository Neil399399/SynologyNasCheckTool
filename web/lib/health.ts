import { type BadgeTone } from "@/components/status-badge";
import {
  Disk,
  HardwareDetails,
  Health,
  Level,
  NasStatus,
  Outcome,
  Space,
} from "@/types/backup";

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
  powered_off: "gray",
  pending: "gray",
};

export const LEVEL_TONE: Record<Level, BadgeTone> = {
  critical: "red",
  warning: "amber",
  unknown: "amber",
  busy: "blue",
  ok: "green",
};

export const isAbnormal = (health: Health) => HEALTH_TONE[health] === "red";
export const needsAttention = (health: Health) =>
  HEALTH_TONE[health] === "amber";

/** Everything that went wrong with a NAS, for people to read. */
export function nasProblems(nas: NasStatus, t: (key: string) => string) {
  const packages = [nas.hyper_backup, nas.active_backup, nas.hardware];

  return [
    nas.error,
    nas.login_rejected && t("login_rejected"),
    // Package details are old news while the whole NAS is unreachable.
    ...(nas.error ? [] : packages.flatMap((p) => [p.error, ...p.warnings])),
  ].filter(Boolean);
}

type Translate = (key: string, values?: Record<string, unknown>) => string;

/** Why a disk is not simply healthy, including the raw codes of DSM. */
export function diskReasons(disk: Disk, t: Translate): string[] {
  return [
    disk.too_many_bad_sectors && t("too_many_bad_sectors"),
    disk.life_too_low && t("life_too_low"),
    ...disk.codes,
  ].filter((reason) => typeof reason === "string");
}

export function spaceReasons(space: Space, t: Translate): string[] {
  return [...(space.full ? [t("almost_full")] : []), ...space.codes];
}

/** One line for each part of the NAS that needs someone to look at it. */
export function hardwareProblems(
  details: HardwareDetails,
  t: Translate,
): string[] {
  const line = (name: string, level: Level, reasons: string[]) =>
    level === "ok" || level === "busy"
      ? []
      : [`${name}: ${[t(`level.${level}`), ...reasons].join(" · ")}`];

  return [
    ...details.system_codes.map((code) => `${t("system_partition")}: ${code}`),
    ...(details.temperature_warning ? [t("temperature_warning")] : []),
    ...details.disks.flatMap((disk) =>
      line(disk.name, disk.level, diskReasons(disk, t)),
    ),
    ...details.pools.flatMap((pool) =>
      line(spaceName("pool", pool, t), pool.level, spaceReasons(pool, t)),
    ),
    ...details.volumes.flatMap((volume) =>
      line(
        spaceName("volume", volume, t),
        volume.level,
        spaceReasons(volume, t),
      ),
    ),
  ];
}

export function spaceName(
  kind: "pool" | "volume",
  space: Space,
  t: Translate,
): string {
  return space.number === null
    ? space.id
    : t(`${kind}_name`, { number: space.number });
}

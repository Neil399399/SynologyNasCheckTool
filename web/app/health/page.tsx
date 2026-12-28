"use client";

import { Input } from "@heroui/react";
import React from "react";
import { useTranslation } from "react-i18next";

import { DsmLink } from "@/components/dsm-link";
import { SearchIcon } from "@/components/icons/searchIcon";
import { OverviewGate, RefreshButton } from "@/components/overview-gate";
import { StatusBadge } from "@/components/status-badge";
import {
  addressText,
  cardId,
  formatBytes,
  formatTime,
  siteLabel,
} from "@/lib/format";
import {
  diskReasons,
  hardwareProblems,
  LEVEL_TONE,
  NAS_TONE,
  spaceName,
  spaceReasons,
} from "@/lib/health";
import {
  Disk,
  HardwareDetails,
  Level,
  NasStatus,
  Overview,
  PowerTask,
  Space,
} from "@/types/backup";

const LEVELS: Level[] = ["critical", "warning", "unknown", "busy", "ok"];

const BAR_COLOR: Partial<Record<Level, string>> = {
  critical: "bg-red-500",
  warning: "bg-amber-400",
};

/** No green light for data that can no longer be confirmed. */
function LevelBadge({ level, stale }: { level: Level; stale: boolean }) {
  const { t } = useTranslation();

  return (
    <StatusBadge
      label={t(`level.${level}`)}
      tone={stale ? "gray" : LEVEL_TONE[level]}
    />
  );
}

function Reasons({ reasons }: { reasons: string[] }) {
  if (reasons.length === 0) return null;

  return (
    <div className="mt-1 text-[12px] text-default-600 [overflow-wrap:anywhere]">
      {reasons.join(" · ")}
    </div>
  );
}

function Group({
  title,
  empty,
  children,
}: {
  title: string;
  empty: boolean;
  children: React.ReactNode;
}) {
  const { t } = useTranslation();

  return (
    <div>
      <h3 className="mb-2 text-[13px] font-bold">{title}</h3>
      {empty ? (
        <p className="text-[13px] text-default-500">{t("no_disks")}</p>
      ) : (
        <ul className="divide-y divide-divider rounded-xl border border-divider">
          {children}
        </ul>
      )}
    </div>
  );
}

function SpaceRow({
  kind,
  space,
  stale,
}: {
  kind: "pool" | "volume";
  space: Space;
  stale: boolean;
}) {
  const { t } = useTranslation();
  const { total, used } = space;
  // A pool is usually fully assigned to its volumes, so its usage says nothing.
  const percent =
    kind === "volume" && total && used !== null
      ? Math.min(100, Math.floor((used / total) * 100))
      : null;

  return (
    <li className="px-3.5 py-2.5">
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <div className="text-[13.5px] font-semibold">
            {spaceName(kind, space, t)}
          </div>
          <div className="text-[12px] text-default-500">
            {[
              space.raid &&
                t(`raid.${space.raid}`, { defaultValue: space.raid }),
              kind === "pool" && total !== null && formatBytes(total),
            ]
              .filter(Boolean)
              .join(" · ")}
          </div>
        </div>
        <LevelBadge level={space.level} stale={stale} />
      </div>
      {percent !== null && total && used !== null && (
        <div className="mt-2">
          <div
            aria-label={spaceName(kind, space, t)}
            aria-valuemax={100}
            aria-valuemin={0}
            aria-valuenow={percent}
            className="h-1.5 overflow-hidden rounded-full bg-default-200"
            role="progressbar"
          >
            <div
              className={`h-full rounded-full ${stale ? "bg-default-400" : (BAR_COLOR[space.level] ?? "bg-primary")}`}
              style={{ width: `${percent}%` }}
            />
          </div>
          <div className="mt-1 flex justify-between text-[12px] text-default-500">
            <span>
              {t("used_of", {
                used: formatBytes(used),
                total: formatBytes(total),
              })}
            </span>
            <span className="font-mono">{percent}%</span>
          </div>
        </div>
      )}
      <Reasons reasons={spaceReasons(space, t)} />
    </li>
  );
}

function DiskRow({ disk, stale }: { disk: Disk; stale: boolean }) {
  const { t } = useTranslation();
  const facts = [
    disk.ssd ? "SSD" : null,
    disk.size !== null && formatBytes(disk.size),
    disk.remaining_life !== null &&
      t("remaining_life", { percent: disk.remaining_life }),
  ].filter(Boolean);

  return (
    <li className="px-3.5 py-2.5">
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <div className="text-[13.5px] font-semibold">{disk.name}</div>
          <div className="text-[12px] text-default-500 [overflow-wrap:anywhere]">
            {[disk.model, ...facts].filter(Boolean).join(" · ")}
          </div>
        </div>
        <span className="whitespace-nowrap font-mono text-[12.5px] text-default-600">
          {disk.temperature !== null ? `${disk.temperature} °C` : "—"}
        </span>
        <LevelBadge level={disk.level} stale={stale} />
      </div>
      <Reasons reasons={diskReasons(disk, t)} />
    </li>
  );
}

function PowerRow({ task }: { task: PowerTask }) {
  const { t } = useTranslation();
  const days =
    task.weekdays.length === 7
      ? t("every_day")
      : task.weekdays.map((day) => t(`weekday.${day}`)).join(t("list_comma"));
  const time = [task.hour, task.minute]
    .map((part) => String(part).padStart(2, "0"))
    .join(":");

  return (
    <li
      className={`flex items-center gap-3 px-3.5 py-2.5 text-[13.5px] ${task.enabled ? "" : "text-default-400"}`}
    >
      <span className="shrink-0 font-semibold">
        {t(task.on ? "power_on" : "power_off")}
      </span>
      <span className="min-w-0 flex-1 text-[12.5px]">
        {days}
        {!task.enabled && ` · ${t("disabled")}`}
      </span>
      <span className="font-mono">{time}</span>
    </li>
  );
}

function PowerSchedule({ tasks }: { tasks: PowerTask[] | null }) {
  const { t } = useTranslation();

  if (!tasks) {
    return (
      <div>
        <h3 className="mb-2 text-[13px] font-bold">{t("power_schedule")}</h3>
        <p className="text-[13px] text-default-500">
          {t("power_schedule_unknown")}
        </p>
      </div>
    );
  }

  return (
    <Group empty={tasks.length === 0} title={t("power_schedule")}>
      {tasks.map((task, index) => (
        <PowerRow key={index} task={task} />
      ))}
    </Group>
  );
}

function SystemFacts({ details }: { details: HardwareDetails }) {
  const { t } = useTranslation();
  const show = (value: number | null, unit: string) =>
    value === null ? "—" : `${value}${unit}`;
  const facts = [
    ["temperature", show(details.temperature, " °C")],
    ["cpu", show(details.cpu_percent, "%")],
    ["memory", show(details.memory_percent, "%")],
    [
      "uptime",
      details.uptime_seconds === null
        ? "—"
        : t("days", { count: Math.floor(details.uptime_seconds / 86400) }),
    ],
  ];

  return (
    <dl className="grid grid-cols-2 gap-3 sm:grid-cols-4">
      {facts.map(([key, value]) => (
        <div key={key} className="rounded-xl bg-default-100 px-3 py-2">
          <dt className="text-[11px] text-default-500">{t(key)}</dt>
          <dd className="text-[15px] font-semibold text-default-800">
            {value}
          </dd>
        </div>
      ))}
    </dl>
  );
}

function HardwareCard({ nas, marked }: { nas: NasStatus; marked: boolean }) {
  const { t } = useTranslation();
  const { hardware } = nas;
  const { details, stale } = hardware;
  const off = nas.state === "powered_off";
  const errors = [nas.error, hardware.error, ...hardware.warnings].filter(
    Boolean,
  );
  const system = details
    ? hardwareProblems({ ...details, disks: [], pools: [], volumes: [] }, t)
    : [];
  const missing =
    hardware.state === "not_installed"
      ? "hardware_missing"
      : errors.length > 0
        ? "hardware_failed"
        : "hardware_pending";

  return (
    <section
      className={`flex scroll-mt-20 flex-col gap-4 rounded-2xl border bg-content1 p-4 shadow-sm sm:p-5 ${marked ? "border-primary ring-2 ring-primary/40" : "border-divider"}`}
      id={cardId(nas)}
    >
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h2 className="break-words text-[15px] font-bold">
            {siteLabel(nas)}
          </h2>
          <p className="text-[12.5px] text-default-500">
            {[details?.model, details?.dsm_version].filter(Boolean).join(" · ")}
          </p>
          <DsmLink address={nas.address} className="mt-0.5 text-[12.5px]">
            {t("open_dsm")}
          </DsmLink>
        </div>
        {off ? (
          <StatusBadge
            label={t("nas_state.powered_off")}
            tone={NAS_TONE.powered_off}
          />
        ) : stale || errors.length > 0 ? (
          <StatusBadge label={t("health.stale")} tone="red" />
        ) : (
          details && <LevelBadge level={details.level} stale={false} />
        )}
      </div>

      {(errors.length > 0 || system.length > 0) && (
        <ul className="flex flex-col gap-1 rounded-xl bg-default-100 p-3 text-[12.5px] text-default-700 [overflow-wrap:anywhere]">
          {[...errors, ...system].map((line, index) => (
            <li key={index}>{line}</li>
          ))}
        </ul>
      )}

      {details ? (
        <>
          <SystemFacts details={details} />
          <Group empty={details.volumes.length === 0} title={t("volumes")}>
            {details.volumes.map((space, index) => (
              <SpaceRow key={index} kind="volume" space={space} stale={stale} />
            ))}
          </Group>
          <Group empty={details.pools.length === 0} title={t("pools")}>
            {details.pools.map((space, index) => (
              <SpaceRow key={index} kind="pool" space={space} stale={stale} />
            ))}
          </Group>
          <Group empty={details.disks.length === 0} title={t("disks")}>
            {details.disks.map((disk, index) => (
              <DiskRow key={index} disk={disk} stale={stale} />
            ))}
          </Group>
          {details.power_schedule !== undefined && (
            <PowerSchedule tasks={details.power_schedule} />
          )}
          {hardware.read_at && (
            <p className="mt-auto text-[12px] text-default-500">
              {t("checked")} {formatTime(hardware.read_at)}
              {stale &&
                ` · ${t(off ? "hardware_before_off" : "hardware_stale")}`}
            </p>
          )}
        </>
      ) : (
        <p className="text-[13px] text-default-500">{t(missing)}</p>
      )}
    </section>
  );
}

/** Unreadable first, then the worst level. */
function rank({ hardware, error, state }: NasStatus) {
  const lost = hardware.stale && state !== "powered_off";

  if (error || hardware.error || lost) return -1;

  return hardware.details
    ? LEVELS.indexOf(hardware.details.level)
    : LEVELS.length;
}

function matches(nas: NasStatus, search: string) {
  const { details } = nas.hardware;
  const text = [
    siteLabel(nas),
    addressText(nas),
    details?.model,
    details?.dsm_version,
    ...(details?.disks.map((disk) => disk.model) ?? []),
  ];

  return text.join("\n").toLowerCase().includes(search.trim().toLowerCase());
}

function Health({ data }: { data: Overview }) {
  const { t } = useTranslation();
  const [search, setSearch] = React.useState("");
  const [target, setTarget] = React.useState("");

  // The cards only exist once the data is loaded, too late for the browser's own jump.
  React.useEffect(() => {
    const id = window.location.hash.slice(1);

    setTarget(id);
    document.getElementById(id)?.scrollIntoView();
  }, []);

  const list = data.nas
    .filter((nas) => matches(nas, search))
    .sort((a, b) => rank(a) - rank(b));

  return (
    <>
      <div className="flex flex-wrap items-center gap-2.5">
        <Input
          isClearable
          aria-label={t("search_health")}
          className="w-full shrink-0 sm:w-80"
          placeholder={t("search_health")}
          startContent={<SearchIcon />}
          value={search}
          onValueChange={setSearch}
        />
        <RefreshButton data={data} />
      </div>
      {list.length === 0 && (
        <p className="py-10 text-center text-sm text-default-500">
          {t(data.nas.length > 0 ? "no_match_nas" : "no_connections")}
        </p>
      )}
      <div className="grid grid-cols-1 items-start gap-4 xl:grid-cols-2">
        {list.map((nas) => (
          <HardwareCard
            key={nas.id}
            marked={cardId(nas) === target}
            nas={nas}
          />
        ))}
      </div>
    </>
  );
}

export default function HealthPage() {
  return <OverviewGate>{(data) => <Health data={data} />}</OverviewGate>;
}

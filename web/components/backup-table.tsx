"use client";

import {
  Input,
  Table,
  TableBody,
  TableCell,
  TableColumn,
  TableHeader,
  TableRow,
} from "@heroui/react";
import React from "react";
import { useTranslation } from "react-i18next";

import { SearchIcon } from "./icons/searchIcon";
import { RefreshButton } from "./overview-gate";
import { StatusBadge } from "./status-badge";
import { dataTableClassNames } from "./tableStyles";
import { TaskModal } from "./task-modal";
import { TimeCell } from "./time-cell";

import { siteLabel } from "@/lib/format";
import {
  HEALTH_TONE,
  isAbnormal,
  needsAttention,
  OUTCOME_TONE,
} from "@/lib/health";
import { BackupTask, Overview } from "@/types/backup";

const FILTERS = {
  all: () => true,
  abnormal: (task: BackupTask) => isAbnormal(task.health),
  attention: (task: BackupTask) => needsAttention(task.health),
  hyper_backup_short: (task: BackupTask) => task.source === "hyper_backup",
  active_backup_short: (task: BackupTask) => task.source === "active_backup",
};

type Filter = keyof typeof FILTERS;

const COLUMNS = [
  "status",
  "task",
  "type",
  "last_result",
  "last_success",
  "next_run",
  "devices",
];

function matches(task: BackupTask, search: string) {
  const text = [task.name, siteLabel(task), ...task.devices.map((d) => d.name)];

  return text.join("\n").toLowerCase().includes(search.trim().toLowerCase());
}

/** A task can be failed and overdue at once; both matter. */
export function HealthBadges({ task }: { task: BackupTask }) {
  const { t } = useTranslation();

  return (
    <div className="flex flex-wrap gap-1">
      <StatusBadge
        label={t(`health.${task.health}`)}
        tone={HEALTH_TONE[task.health]}
      />
      {task.overdue && task.health !== "overdue" && (
        <StatusBadge label={t("health.overdue")} tone="red" />
      )}
    </div>
  );
}

function LastSuccess({ task, now }: { task: BackupTask; now: number }) {
  const { t } = useTranslation();

  if (task.last_success) return <TimeCell now={now} time={task.last_success} />;

  return (
    <span className="text-[13px] text-default-500">
      {t(task.last_success_known ? "none_found" : "cannot_determine")}
    </span>
  );
}

function Devices({ task }: { task: BackupTask }) {
  const { t } = useTranslation();
  const failed = task.devices.filter((d) => d.outcome === "failed");

  if (failed.length > 0) {
    return (
      <span className="text-[13px] font-medium text-danger">
        {t("failed_devices", { names: failed.map((d) => d.name).join("、") })}
      </span>
    );
  }

  return (
    <span className="text-[13px] text-default-500">
      {task.devices.length > 0
        ? t("device_count", { count: task.devices.length })
        : "—"}
    </span>
  );
}

function renderCell(
  task: BackupTask,
  column: string,
  now: number,
  t: (key: string) => string,
) {
  switch (column) {
    case "status":
      return <HealthBadges task={task} />;
    case "task":
      return (
        <div>
          <div className="text-[13.5px] font-semibold text-default-800">
            {task.name}
          </div>
          <div className="text-[11.5px] text-default-500">
            {siteLabel(task)}
          </div>
        </div>
      );
    case "type":
      return (
        <div>
          <div className="whitespace-nowrap text-[13px] text-default-600">
            {t(`${task.source}_short`)}
          </div>
          {task.kind && (
            <div className="text-[11.5px] text-default-500">
              {t(`kind.${task.kind}`)}
            </div>
          )}
        </div>
      );
    case "last_result":
      return (
        <StatusBadge
          label={t(`outcome.${task.outcome}`)}
          // No green light for a result that can no longer be confirmed.
          tone={task.health === "stale" ? "gray" : OUTCOME_TONE[task.outcome]}
        />
      );
    case "last_success":
      return <LastSuccess now={now} task={task} />;
    case "next_run":
      return task.next_run ? (
        <TimeCell now={now} time={task.next_run} />
      ) : (
        <span className="text-[13px] text-default-500">
          {t("not_scheduled")}
        </span>
      );
    default:
      return <Devices task={task} />;
  }
}

function TaskCard({
  task,
  now,
  onOpen,
}: {
  task: BackupTask;
  now: number;
  onOpen: () => void;
}) {
  const { t } = useTranslation();

  return (
    <button
      className="w-full rounded-2xl border border-divider bg-background p-3.5 text-left shadow-[0_1px_2px_rgba(20,20,40,0.05)]"
      type="button"
      onClick={onOpen}
    >
      <div className="flex items-start gap-2.5">
        <div className="min-w-0 flex-1">
          <div className="break-words text-[14px] font-semibold text-default-800">
            {task.name}
          </div>
          <div className="text-[12px] text-default-500">
            {siteLabel(task)} · {t(`${task.source}_short`)}
          </div>
        </div>
        <HealthBadges task={task} />
      </div>
      <div className="mt-3 grid grid-cols-2 gap-3 border-t border-divider pt-2.5">
        {["last_success", "devices"].map((column) => (
          <div key={column} className="min-w-0">
            <div className="text-[10.5px] font-medium uppercase tracking-wide text-default-500">
              {t(column)}
            </div>
            {renderCell(task, column, now, t)}
          </div>
        ))}
      </div>
    </button>
  );
}

export function BackupTable({ data }: { data: Overview }) {
  const { t, i18n } = useTranslation();
  const [search, setSearch] = React.useState("");
  const [filter, setFilter] = React.useState<Filter>("all");
  const [openId, setOpenId] = React.useState<string | null>(null);

  // The server sorts the worst tasks first.
  const tasks = data.tasks.filter(
    (task) => FILTERS[filter](task) && matches(task, search),
  );
  const openTask = data.tasks.find((task) => task.id === openId) ?? null;
  const waiting = data.nas.some((nas) => nas.state === "pending");
  const empty = t(
    data.tasks.length > 0
      ? "no_match"
      : waiting
        ? "waiting_first_read"
        : "no_tasks",
  );

  return (
    <>
      <div className="flex flex-wrap items-center gap-2.5">
        <Input
          isClearable
          aria-label={t("search_placeholder")}
          className="w-full shrink-0 sm:w-64"
          placeholder={t("search_placeholder")}
          startContent={<SearchIcon />}
          value={search}
          onValueChange={setSearch}
        />
        <div className="flex max-w-full gap-0.5 overflow-x-auto rounded-[10px] bg-default-100 p-[3px]">
          {(Object.keys(FILTERS) as Filter[]).map((key) => (
            <button
              key={key}
              aria-pressed={filter === key}
              className={[
                "h-8 cursor-pointer whitespace-nowrap rounded-[7px] border-0 px-3 text-[13px] transition-all",
                filter === key
                  ? "bg-background font-semibold text-default-900 shadow-sm"
                  : "bg-transparent font-medium text-default-500 hover:text-default-700",
              ].join(" ")}
              type="button"
              onClick={() => setFilter(key)}
            >
              {t(key)}
            </button>
          ))}
        </div>
        <RefreshButton data={data} />
      </div>

      {/* Tablet / desktop: full table */}
      <div className="hidden md:block">
        <Table
          key={i18n.language}
          aria-label={t("backups")}
          classNames={{
            ...dataTableClassNames,
            tr: "cursor-pointer border-b border-divider last:border-b-0 hover:bg-default-50",
          }}
          onRowAction={(key) => setOpenId(String(key))}
        >
          <TableHeader>
            {COLUMNS.map((column) => (
              <TableColumn key={column}>{t(column)}</TableColumn>
            ))}
          </TableHeader>
          <TableBody emptyContent={empty}>
            {tasks.map((task) => (
              <TableRow key={task.id}>
                {COLUMNS.map((column) => (
                  <TableCell key={column}>
                    {renderCell(task, column, data.generated_at, t)}
                  </TableCell>
                ))}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </div>

      {/* Phone: cards */}
      <div className="flex flex-col gap-3 md:hidden">
        {tasks.map((task) => (
          <TaskCard
            key={task.id}
            now={data.generated_at}
            task={task}
            onOpen={() => setOpenId(task.id)}
          />
        ))}
        {tasks.length === 0 && (
          <p className="py-10 text-center text-sm text-default-500">{empty}</p>
        )}
      </div>

      <TaskModal
        address={data.nas.find((nas) => nas.id === openTask?.nas_id)?.address}
        now={data.generated_at}
        task={openTask}
        onClose={() => setOpenId(null)}
      />
    </>
  );
}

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

import { BatchModal } from "@/components/batch-modal";
import { ConnectionModal } from "@/components/connection-modal";
import { DeleteConnectionModal } from "@/components/delete-connection-modal";
import { DsmLink } from "@/components/dsm-link";
import { EditIcon, TrashIcon } from "@/components/icons";
import { SearchIcon } from "@/components/icons/searchIcon";
import { Notice } from "@/components/notice";
import { OverviewGate, RefreshButton } from "@/components/overview-gate";
import { StatusBadge, type BadgeTone } from "@/components/status-badge";
import {
  dataTableClassNames,
  rowActionClass,
  rowActionDangerClass,
} from "@/components/tableStyles";
import { TimeCell } from "@/components/time-cell";
import { useSession } from "@/lib/api";
import { nasProblems, NAS_TONE } from "@/lib/health";
import { NasStatus, Overview, PackageStatus } from "@/types/backup";

const PACKAGE_TONE: Record<PackageStatus["state"], BadgeTone> = {
  read: "green",
  failed: "red",
  not_installed: "gray",
  pending: "gray",
};

const COLUMNS = [
  "company",
  "address",
  "user",
  "status",
  "packages",
  "last_checked",
  "actions",
] as const;

type Column = (typeof COLUMNS)[number];
type Dialog =
  | { type: "edit" | "delete"; nas: NasStatus }
  | { type: "add" | "batch" };

function addressText({ address }: NasStatus) {
  return address.type === "lan"
    ? `${address.host}:${address.port}`
    : address.id;
}

function Packages({ nas }: { nas: NasStatus }) {
  const { t } = useTranslation();

  // While the NAS is unreachable, an earlier "read" is not current.
  if (nas.state === "unreachable") {
    return (
      <span className="text-[13px] text-default-500">
        {t("cannot_determine")}
      </span>
    );
  }

  return (
    <div className="flex flex-col gap-1.5">
      {(["hyper_backup", "active_backup"] as const).map((key) => (
        <div key={key} className="flex items-center gap-2">
          <span className="w-[96px] shrink-0 text-[12.5px] leading-tight text-default-600">
            {t(key)}
          </span>
          <StatusBadge
            label={t(`package_state.${nas[key].state}`)}
            tone={PACKAGE_TONE[nas[key].state]}
          />
        </div>
      ))}
    </div>
  );
}

function Status({ nas }: { nas: NasStatus }) {
  const { t } = useTranslation();

  return (
    <div className="max-w-[260px]">
      <StatusBadge
        label={t(`nas_state.${nas.state}`)}
        tone={NAS_TONE[nas.state]}
      />
      {nasProblems(nas, t).map((problem, index) => (
        <div
          key={index}
          className="mt-1 text-[12px] text-default-600 [overflow-wrap:anywhere]"
        >
          {problem}
        </div>
      ))}
    </div>
  );
}

function Actions({
  nas,
  open,
}: {
  nas: NasStatus;
  open: (dialog: Dialog) => void;
}) {
  const { t } = useTranslation();

  return (
    <div className="flex justify-end gap-0.5">
      <button
        aria-label={t("edit")}
        className={rowActionClass}
        title={t("edit")}
        type="button"
        onClick={() => open({ type: "edit", nas })}
      >
        <EditIcon size={16} />
      </button>
      <button
        aria-label={t("delete")}
        className={rowActionDangerClass}
        title={t("delete")}
        type="button"
        onClick={() => open({ type: "delete", nas })}
      >
        <TrashIcon size={16} />
      </button>
    </div>
  );
}

function Cell({
  nas,
  column,
  now,
  open,
}: {
  nas: NasStatus;
  column: Column;
  now: number;
  open: (dialog: Dialog) => void;
}) {
  const { t } = useTranslation();

  switch (column) {
    case "company":
      return (
        <div className="min-w-[110px] [overflow-wrap:anywhere]">
          <div className="text-[13.5px] font-semibold text-default-800">
            {nas.company}
          </div>
          <div className="text-[12px] text-default-500">{nas.location}</div>
        </div>
      );
    case "address":
      return (
        <div className="min-w-[165px]">
          <DsmLink address={nas.address} className="font-mono text-[12.5px]">
            {addressText(nas)}
          </DsmLink>
          <div className="text-[12px] text-default-500">
            {t(`address_type.${nas.address.type}`)}
          </div>
        </div>
      );
    case "user":
      return (
        <div className="min-w-[90px] text-[13px] text-default-700 [overflow-wrap:anywhere]">
          {nas.user}
        </div>
      );
    case "status":
      return <Status nas={nas} />;
    case "packages":
      return <Packages nas={nas} />;
    case "last_checked":
      return nas.checked_at ? (
        <TimeCell now={now} time={nas.checked_at} />
      ) : (
        <span className="text-[13px] text-default-500">
          {t("never_checked")}
        </span>
      );
    default:
      return <Actions nas={nas} open={open} />;
  }
}

function Connections({ data }: { data: Overview }) {
  const { t, i18n } = useTranslation();
  const { data: session } = useSession();
  const [search, setSearch] = React.useState("");
  const [dialog, setDialog] = React.useState<Dialog | null>(null);
  const close = () => setDialog(null);
  const now = data.generated_at;
  const columns = COLUMNS.filter((c) => c !== "actions" || data.can_edit);
  const list = data.nas.filter((nas) =>
    [nas.company, nas.location, addressText(nas), nas.user]
      .join("\n")
      .toLowerCase()
      .includes(search.trim().toLowerCase()),
  );
  const empty = t(data.nas.length > 0 ? "no_match" : "no_connections");
  const cell = (nas: NasStatus, column: Column) => (
    <Cell column={column} nas={nas} now={now} open={setDialog} />
  );

  return (
    <>
      {!data.can_edit && (
        <Notice
          title={t(
            session?.login ? "errors.admin_only" : "errors.edit_disabled",
          )}
          tone="amber"
        />
      )}
      <div className="flex flex-wrap items-center gap-2.5">
        <Input
          isClearable
          aria-label={t("search_connections")}
          className="w-full shrink-0 sm:w-64"
          placeholder={t("search_connections")}
          startContent={<SearchIcon />}
          value={search}
          onValueChange={setSearch}
        />
        <RefreshButton data={data} secondary={data.can_edit} />
        {data.can_edit && (
          <button
            className="flex h-10 shrink-0 items-center rounded-[10px] border border-divider bg-background px-4 text-[13.5px] font-semibold text-default-700 hover:bg-default-100"
            type="button"
            onClick={() => setDialog({ type: "batch" })}
          >
            {t("batch_add")}
          </button>
        )}
        {data.can_edit && (
          <button
            className="flex h-10 shrink-0 items-center rounded-[10px] bg-primary px-4 text-[13.5px] font-semibold text-white hover:bg-primary-600"
            type="button"
            onClick={() => setDialog({ type: "add" })}
          >
            {t("add_connection")}
          </button>
        )}
      </div>

      {/* Tablet / desktop: full table */}
      <div className="hidden md:block">
        <Table
          key={i18n.language}
          aria-label={t("nas_devices")}
          classNames={{
            ...dataTableClassNames,
            tr: "border-b border-divider align-top last:border-b-0",
          }}
        >
          <TableHeader>
            {columns.map((column) => (
              <TableColumn key={column}>
                {column === "actions" ? (
                  <span className="sr-only">{t(column)}</span>
                ) : (
                  t(column)
                )}
              </TableColumn>
            ))}
          </TableHeader>
          <TableBody emptyContent={empty}>
            {list.map((nas) => (
              <TableRow key={nas.id}>
                {columns.map((column) => (
                  <TableCell key={column}>{cell(nas, column)}</TableCell>
                ))}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </div>

      {/* Phone: cards */}
      <div className="flex flex-col gap-3 md:hidden">
        {list.map((nas) => (
          <section
            key={nas.id}
            className="rounded-2xl border border-divider bg-background p-3.5 shadow-[0_1px_2px_rgba(20,20,40,0.05)]"
          >
            <div className="flex items-start gap-2.5">
              <div className="min-w-0 flex-1">{cell(nas, "company")}</div>
              {data.can_edit && cell(nas, "actions")}
            </div>
            <div className="mt-2">{cell(nas, "status")}</div>
            <div className="mt-3 grid grid-cols-1 gap-3 border-t border-divider pt-2.5">
              {(["address", "user", "packages", "last_checked"] as const).map(
                (column) => (
                  <div key={column} className="min-w-0">
                    <div className="text-[10.5px] font-medium uppercase tracking-wide text-default-500">
                      {t(column)}
                    </div>
                    {cell(nas, column)}
                  </div>
                ),
              )}
            </div>
          </section>
        ))}
        {list.length === 0 && (
          <p className="py-10 text-center text-sm text-default-500">{empty}</p>
        )}
      </div>

      {(dialog?.type === "add" || dialog?.type === "edit") && (
        <ConnectionModal
          nas={dialog.type === "edit" ? dialog.nas : null}
          onClose={close}
        />
      )}
      {dialog?.type === "batch" && <BatchModal onClose={close} />}
      {dialog?.type === "delete" && (
        <DeleteConnectionModal nas={dialog.nas} onClose={close} />
      )}
    </>
  );
}

export default function NasPage() {
  return <OverviewGate>{(data) => <Connections data={data} />}</OverviewGate>;
}

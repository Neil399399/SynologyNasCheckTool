"use client";

import Link from "next/link";
import React from "react";
import { useTranslation } from "react-i18next";

import { BackupTable } from "@/components/backup-table";
import { Notice } from "@/components/notice";
import { OverviewGate } from "@/components/overview-gate";
import { StatCard } from "@/components/stat-card";
import { cardId, siteLabel } from "@/lib/format";
import {
  hardwareProblems,
  isAbnormal,
  nasProblems,
  needsAttention,
} from "@/lib/health";
import { NasStatus, Overview } from "@/types/backup";

function NasProblem({ nas }: { nas: NasStatus }) {
  const { t } = useTranslation();

  return (
    <Notice
      title={`${siteLabel(nas)} · ${t(`nas_state.${nas.state}`)}`}
      tone={nas.state === "unreachable" ? "red" : "amber"}
    >
      {nasProblems(nas, t).map((reason, index) => (
        <div key={index}>{reason}</div>
      ))}
    </Notice>
  );
}

function HardwareProblem({ nas }: { nas: NasStatus }) {
  const { t } = useTranslation();
  const { details, stale } = nas.hardware;

  // Old findings are not repeated here; the lost connection is reported instead.
  // That does not happen for a NAS that is off, and its disks are not fixed by that.
  if (!details || (stale && nas.state !== "powered_off")) return null;
  const problems = hardwareProblems(details, t);

  if (problems.length === 0) return null;

  return (
    <Notice
      title={`${siteLabel(nas)} · ${t("hardware_problem")}`}
      tone={details.level === "critical" ? "red" : "amber"}
    >
      {problems.map((problem, index) => (
        <div key={index}>{problem}</div>
      ))}
      <Link className="font-semibold underline" href={`/health#${cardId(nas)}`}>
        {t("see_details")}
      </Link>
    </Notice>
  );
}

function Dashboard({ data }: { data: Overview }) {
  const { t } = useTranslation();
  const abnormal = data.tasks.filter((task) => isAbnormal(task.health)).length;
  const attention = data.tasks.filter((task) =>
    needsAttention(task.health),
  ).length;
  const normal = data.tasks.length - abnormal - attention;
  const readable = data.nas.filter((nas) => nas.state === "ok").length;
  const off = data.nas.filter((nas) => nas.state === "powered_off").length;
  const problems = data.nas.filter(
    (nas) => nas.state === "unreachable" || nas.state === "partial",
  );

  if (data.nas.length === 0) {
    return (
      <div className="flex flex-col items-center gap-4 rounded-2xl border border-divider bg-background px-6 py-16 text-center">
        <p className="text-sm text-default-500">{t("no_connections")}</p>
        <Link
          className="flex h-10 items-center rounded-[10px] bg-primary px-4 text-[13.5px] font-semibold text-white hover:bg-primary-600"
          href="/nas"
        >
          {t("go_to_connections")}
        </Link>
      </div>
    );
  }

  return (
    <>
      <div className="grid grid-cols-2 gap-3 sm:gap-4 lg:grid-cols-4">
        <StatCard
          label={t("abnormal")}
          sub={t("abnormal_sub")}
          tone={abnormal > 0 ? "red" : "gray"}
          value={String(abnormal)}
        />
        <StatCard
          label={t("attention")}
          sub={t("attention_sub")}
          tone={attention > 0 ? "amber" : "gray"}
          value={String(attention)}
        />
        <StatCard
          label={t("normal")}
          sub={t("normal_sub")}
          tone={normal > 0 ? "green" : "gray"}
          value={String(normal)}
        />
        <StatCard
          label={t("nas_readable")}
          sub={[
            t("nas_readable_sub", { minutes: data.interval_minutes }),
            off > 0 && t("nas_readable_off", { count: off }),
          ]
            .filter(Boolean)
            .join(" · ")}
          tone={problems.length > 0 ? "red" : "indigo"}
          value={`${readable}/${data.nas.length - off}`}
        />
      </div>
      {problems.map((nas) => (
        <NasProblem key={nas.id} nas={nas} />
      ))}
      {data.nas.map((nas) => (
        <HardwareProblem key={nas.id} nas={nas} />
      ))}
      <BackupTable data={data} />
    </>
  );
}

export default function DashboardPage() {
  return <OverviewGate>{(data) => <Dashboard data={data} />}</OverviewGate>;
}

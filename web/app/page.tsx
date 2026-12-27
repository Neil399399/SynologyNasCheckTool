"use client";

import React from "react";
import { useTranslation } from "react-i18next";

import { BackupTable } from "@/components/backup-table";
import { Notice } from "@/components/notice";
import { OverviewGate } from "@/components/overview-gate";
import { StatCard } from "@/components/stat-card";
import { isAbnormal, needsAttention } from "@/lib/health";
import { NasStatus, Overview } from "@/types/backup";

function NasProblem({ nas }: { nas: NasStatus }) {
  const { t } = useTranslation();
  const packages = [nas.hyper_backup, nas.active_backup];
  const reasons = [
    nas.error,
    nas.login_rejected && t("login_rejected"),
    // Package details are old news while the whole NAS is unreachable.
    ...(nas.error ? [] : packages.flatMap((p) => [p.error, ...p.warnings])),
  ].filter(Boolean);

  return (
    <Notice
      title={`${nas.name} · ${t(`nas_state.${nas.state}`)}`}
      tone={nas.state === "unreachable" ? "red" : "amber"}
    >
      {reasons.map((reason, index) => (
        <div key={index}>{reason}</div>
      ))}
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
  const problems = data.nas.filter(
    (nas) => nas.state === "unreachable" || nas.state === "partial",
  );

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
          sub={t("nas_readable_sub", { minutes: data.interval_minutes })}
          tone={problems.length > 0 ? "red" : "indigo"}
          value={`${readable}/${data.nas.length}`}
        />
      </div>
      {problems.map((nas) => (
        <NasProblem key={nas.name} nas={nas} />
      ))}
      <BackupTable data={data} />
    </>
  );
}

export default function DashboardPage() {
  return <OverviewGate>{(data) => <Dashboard data={data} />}</OverviewGate>;
}

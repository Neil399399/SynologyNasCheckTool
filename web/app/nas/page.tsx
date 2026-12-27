"use client";

import React from "react";
import { useTranslation } from "react-i18next";

import { OverviewGate, RefreshButton } from "@/components/overview-gate";
import { StatusBadge, type BadgeTone } from "@/components/status-badge";
import { TimeCell } from "@/components/time-cell";
import { NAS_TONE } from "@/lib/health";
import { NasStatus, PackageStatus } from "@/types/backup";

const PACKAGE_TONE: Record<PackageStatus["state"], BadgeTone> = {
  read: "green",
  failed: "red",
  not_installed: "gray",
  pending: "gray",
};

function NasCard({ nas, now }: { nas: NasStatus; now: number }) {
  const { t } = useTranslation();
  const problems = [
    nas.error,
    nas.login_rejected && t("login_rejected"),
    ...[nas.hyper_backup, nas.active_backup].flatMap((p) => [
      p.error,
      ...p.warnings,
    ]),
  ].filter(Boolean);

  return (
    <section className="rounded-2xl border border-divider bg-content1 p-5 shadow-sm">
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h2 className="break-words text-[15px] font-bold">{nas.name}</h2>
          <p className="break-all font-mono text-[12px] text-default-500">
            {nas.address}
          </p>
          {nas.via_quickconnect && (
            <p className="text-[12px] text-default-500">
              {t("quickconnect_note")}
            </p>
          )}
        </div>
        <StatusBadge
          label={t(`nas_state.${nas.state}`)}
          tone={NAS_TONE[nas.state]}
        />
      </div>

      <dl className="mt-4 flex flex-col gap-2.5 border-t border-divider pt-4">
        {(["hyper_backup", "active_backup"] as const).map((key) => (
          <div key={key} className="flex items-center justify-between gap-3">
            <dt className="text-[13px] text-default-600">{t(key)}</dt>
            <dd>
              {/* While the NAS is unreachable, an earlier "read" is not current. */}
              {nas.state === "unreachable" ? (
                <span className="text-[13px] text-default-500">
                  {t("cannot_determine")}
                </span>
              ) : (
                <StatusBadge
                  label={t(`package_state.${nas[key].state}`)}
                  tone={PACKAGE_TONE[nas[key].state]}
                />
              )}
            </dd>
          </div>
        ))}
        <div className="flex items-center justify-between gap-3">
          <dt className="text-[13px] text-default-600">{t("last_checked")}</dt>
          <dd className="text-right">
            {nas.checked_at ? (
              <TimeCell now={now} time={nas.checked_at} />
            ) : (
              <span className="text-[13px] text-default-500">
                {t("never_checked")}
              </span>
            )}
          </dd>
        </div>
      </dl>

      {problems.length > 0 && (
        <ul className="mt-4 flex flex-col gap-1.5 rounded-xl bg-default-100 p-3 text-[12.5px] text-default-700">
          {problems.map((problem, index) => (
            <li key={index} className="break-words">
              {problem}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

export default function NasPage() {
  return (
    <OverviewGate>
      {(data) => (
        <>
          <div className="flex">
            <RefreshButton data={data} />
          </div>
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
            {data.nas.map((nas) => (
              <NasCard key={nas.name} nas={nas} now={data.generated_at} />
            ))}
          </div>
        </>
      )}
    </OverviewGate>
  );
}

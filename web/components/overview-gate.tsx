"use client";

import { Spinner } from "@heroui/react";
import React from "react";
import { useTranslation } from "react-i18next";

import { Notice } from "./notice";

import { useOverview, useRefresh } from "@/lib/api";
import { Overview } from "@/types/backup";

/** Loads the overview and handles the states every page shares. */
export function OverviewGate({
  children,
}: {
  children: (data: Overview) => React.ReactNode;
}) {
  const { t } = useTranslation();
  const { data, isLoading, isError } = useOverview();

  if (isLoading) {
    return (
      <div className="flex h-48 items-center justify-center">
        <Spinner />
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      {isError && (
        <Notice title={t("server_down")} tone="red">
          {t(data ? "server_down_body" : "loading_failed")}
        </Notice>
      )}
      {data && children(data)}
    </div>
  );
}

export function RefreshButton({ data }: { data: Overview }) {
  const { t } = useTranslation();
  const refresh = useRefresh();
  const busy = refresh.isPending || data.nas.some((nas) => nas.collecting);

  return (
    <button
      className="ml-auto flex h-10 shrink-0 items-center rounded-[10px] bg-primary px-4 text-[13.5px] font-semibold text-white hover:bg-primary-600 disabled:cursor-not-allowed disabled:opacity-60"
      disabled={busy}
      type="button"
      onClick={() => refresh.mutate()}
    >
      {t(busy ? "refreshing" : "refresh")}
    </button>
  );
}

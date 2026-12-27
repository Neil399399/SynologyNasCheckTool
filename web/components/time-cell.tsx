"use client";

import React from "react";
import { useTranslation } from "react-i18next";

import { formatRelative, formatTime } from "@/lib/format";

export function TimeCell({ time, now }: { time: number; now: number }) {
  const { i18n } = useTranslation();

  return (
    <div>
      <div className="text-[13px] text-default-700">
        {formatRelative(time, now, i18n.language)}
      </div>
      <div className="whitespace-nowrap font-mono text-[11.5px] text-default-500">
        {formatTime(time)}
      </div>
    </div>
  );
}

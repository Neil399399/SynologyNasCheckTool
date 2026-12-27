import React from "react";

const TONES = {
  red: "text-red-500 dark:text-red-400",
  amber: "text-amber-500 dark:text-amber-400",
  green: "text-emerald-500 dark:text-emerald-400",
  gray: "text-default-400",
  indigo: "text-violet-500 dark:text-violet-400",
} as const;

interface StatCardProps {
  label: string;
  value: string;
  tone: keyof typeof TONES;
  sub: string;
}

export function StatCard({ label, value, tone, sub }: StatCardProps) {
  return (
    <div className="flex flex-col gap-3 overflow-hidden rounded-2xl border border-divider bg-content1 p-4 shadow-sm sm:p-5">
      <span className="text-[11px] font-semibold uppercase tracking-[0.12em] text-default-500">
        {label}
      </span>
      <span
        className={`font-mono text-[26px] font-extrabold leading-none ${TONES[tone]}`}
      >
        {value}
      </span>
      <span className="text-[12px] text-default-500">{sub}</span>
    </div>
  );
}

import React from "react";

const TONES = {
  green:
    "bg-green-50  text-green-700  dark:bg-green-950/50  dark:text-green-400",
  amber:
    "bg-amber-50  text-amber-700  dark:bg-amber-950/50  dark:text-amber-400",
  blue: "bg-blue-50   text-blue-700   dark:bg-blue-950/50   dark:text-blue-400",
  red: "bg-red-50    text-red-700    dark:bg-red-950/50    dark:text-red-400",
  gray: "bg-default-100 text-default-600 dark:bg-default-800/60 dark:text-default-400",
  indigo:
    "bg-violet-50 text-violet-700 dark:bg-violet-950/50 dark:text-violet-400",
};

const DOTS = {
  green: "bg-green-500",
  amber: "bg-amber-400",
  blue: "bg-blue-500",
  red: "bg-red-500",
  gray: "bg-default-400",
  indigo: "bg-violet-500",
};

export type BadgeTone = keyof typeof TONES;

export function StatusBadge({
  label,
  tone,
}: {
  label: string;
  tone: BadgeTone;
}) {
  return (
    <span
      className={`inline-flex items-center gap-1.5 whitespace-nowrap rounded-full px-2.5 py-1 text-[12px] font-semibold ${TONES[tone] ?? TONES.gray}`}
    >
      <span
        className={`h-1.5 w-1.5 shrink-0 rounded-full ${DOTS[tone] ?? DOTS.gray}`}
      />
      {label}
    </span>
  );
}

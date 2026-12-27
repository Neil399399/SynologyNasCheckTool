import React from "react";

const TONES = {
  red: "border-danger-200 bg-danger-50 text-danger-700 dark:text-danger-600",
  amber:
    "border-warning-200 bg-warning-50 text-warning-700 dark:text-warning-600",
};

interface NoticeProps {
  tone: keyof typeof TONES;
  title: string;
  children?: React.ReactNode;
}

export function Notice({ tone, title, children }: NoticeProps) {
  return (
    <div
      className={`rounded-2xl border px-4 py-3 text-[13px] ${TONES[tone]}`}
      role="status"
    >
      <div className="font-semibold">{title}</div>
      {children && <div className="mt-0.5 break-words">{children}</div>}
    </div>
  );
}

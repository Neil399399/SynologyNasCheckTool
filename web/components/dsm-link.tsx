"use client";

import React from "react";
import { useTranslation } from "react-i18next";

import { ExternalLinkIcon } from "./icons";

import { dsmUrl } from "@/lib/format";
import { Address } from "@/types/backup";

interface DsmLinkProps {
  address: Address;
  className?: string;
  children: React.ReactNode;
}

/** Opens the NAS itself in a new tab. */
export function DsmLink({ address, className = "", children }: DsmLinkProps) {
  const { t } = useTranslation();

  return (
    <a
      className={`inline-flex items-center gap-1.5 text-primary hover:underline ${className}`}
      href={dsmUrl(address)}
      rel="noopener noreferrer"
      target="_blank"
      title={t("open_dsm")}
    >
      <span className="break-all">{children}</span>
      <ExternalLinkIcon className="shrink-0" size={13} />
    </a>
  );
}

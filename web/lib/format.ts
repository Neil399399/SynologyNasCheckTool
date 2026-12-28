import { Address } from "@/types/backup";

const pad = (value: number) => String(value).padStart(2, "0");

/** 2026-12-25 22:00, in the browser's time zone. */
export function formatTime(epoch: number): string {
  const d = new Date(epoch * 1000);

  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function formatRelative(
  epoch: number,
  now: number,
  lang: string,
): string {
  const format = new Intl.RelativeTimeFormat(lang === "en" ? "en" : "zh-TW");
  const minutes = Math.round((epoch - now) / 60);

  if (Math.abs(minutes) < 60) return format.format(minutes, "minute");
  if (Math.abs(minutes) < 48 * 60)
    return format.format(Math.round(minutes / 60), "hour");

  return format.format(Math.round(minutes / 1440), "day");
}

export function siteLabel(site: { company: string; location: string }) {
  return [site.company, site.location].filter(Boolean).join(" · ");
}

/** Anchor of the card on the NAS status page. */
export const cardId = (nas: { id: number }) => `nas-${nas.id}`;

export function addressText({ address }: { address: Address }) {
  return address.type === "lan"
    ? `${address.host}:${address.port}`
    : address.id;
}

/** The sign-in page of DSM. */
export function dsmUrl(address: Address) {
  if (address.type === "quickconnect") {
    return `https://quickconnect.to/${address.id}`;
  }
  // An IPv6 address needs brackets in a URL.
  const host = address.host.includes(":") ? `[${address.host}]` : address.host;

  return `https://${host}:${address.port}`;
}

/** Decimal units would not match DSM, which shows 1 TB as 1024 GB. */
export function formatBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  let value = bytes;
  let unit = 0;

  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }

  return `${value.toFixed(value < 100 && unit > 0 ? 1 : 0)} ${units[unit]}`;
}

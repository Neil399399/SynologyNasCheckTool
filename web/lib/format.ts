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

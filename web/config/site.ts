export const siteConfig = {
  name: "NAS Backup",
  description: "Backup status of every Synology NAS in one place",
  nav: [
    { label: "backups", href: "/" },
    { label: "nas_health", href: "/health" },
    { label: "nas_devices", href: "/nas" },
    { label: "accounts", href: "/accounts", adminOnly: true },
  ] as { label: string; href: string; adminOnly?: boolean }[],
};

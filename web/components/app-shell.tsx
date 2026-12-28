"use client";

import {
  Dropdown,
  DropdownItem,
  DropdownMenu,
  DropdownTrigger,
  Spinner,
} from "@heroui/react";
import clsx from "clsx";
import NextLink from "next/link";
import { usePathname } from "next/navigation";
import { useEffect, useState, type ReactNode, type SVGProps } from "react";
import { useTranslation } from "react-i18next";

import { PasswordModal } from "./account-modals";
import { LoginPage } from "./login-page";
import { Notice } from "./notice";
import { ThemeSwitch } from "./theme-switch";

import { siteConfig } from "@/config/site";
import { useLogout, useSession } from "@/lib/api";
import { Account } from "@/types/session";

const stroke = (props: SVGProps<SVGSVGElement>) => ({
  width: 18,
  height: 18,
  viewBox: "0 0 24 24",
  fill: "none",
  stroke: "currentColor",
  strokeWidth: 1.8,
  strokeLinecap: "round" as const,
  strokeLinejoin: "round" as const,
  ...props,
});

const NAV_ICONS: Record<string, ReactNode> = {
  "/": (
    <svg {...stroke({})}>
      <path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z" />
      <path d="m9 12 2 2 4-4" />
    </svg>
  ),
  "/health": (
    <svg {...stroke({})}>
      <path d="M22 12h-4l-3 8L9 4l-3 8H2" />
    </svg>
  ),
  "/nas": (
    <svg {...stroke({})}>
      <rect height="8" rx="2" width="20" x="2" y="3" />
      <rect height="8" rx="2" width="20" x="2" y="13" />
      <path d="M6 7h.01M6 17h.01" />
    </svg>
  ),
  "/accounts": (
    <svg {...stroke({})}>
      <circle cx="9" cy="8" r="4" />
      <path d="M2 21a7 7 0 0 1 14 0M16 4a4 4 0 0 1 0 8M18 15a7 7 0 0 1 4 6" />
    </svg>
  ),
};

const LANGS = [
  { key: "zh", label: "繁體中文" },
  { key: "en", label: "English" },
];

function LanguageMenu({ className }: { className?: string }) {
  const { t, i18n } = useTranslation();
  const current = LANGS.find((l) => l.key === i18n.language) ?? LANGS[0];

  return (
    <Dropdown placement="bottom-end">
      <DropdownTrigger>
        <button
          className={clsx(
            "items-center gap-1.5 rounded-lg border border-divider bg-default-100 px-3 py-1.5 text-[12.5px] font-medium text-default-600 hover:bg-default-200",
            className,
          )}
          type="button"
        >
          {current.label}
          <span className="text-default-400">{current.key}</span>
        </button>
      </DropdownTrigger>
      <DropdownMenu
        aria-label={t("select_lng")}
        selectedKeys={new Set([current.key])}
        selectionMode="single"
        onAction={(key) => i18n.changeLanguage(String(key))}
      >
        {LANGS.map((l) => (
          <DropdownItem key={l.key}>{l.label}</DropdownItem>
        ))}
      </DropdownMenu>
    </Dropdown>
  );
}

function AccountMenu({ account }: { account: Account }) {
  const { t } = useTranslation();
  const logout = useLogout();
  const [changing, setChanging] = useState(false);

  return (
    <>
      <Dropdown placement="bottom-end">
        <DropdownTrigger>
          <button
            className="flex max-w-40 items-center gap-1.5 rounded-lg border border-divider bg-default-100 px-3 py-1.5 text-[12.5px] font-medium text-default-600 hover:bg-default-200"
            type="button"
          >
            <span className="truncate">{account.name}</span>
          </button>
        </DropdownTrigger>
        <DropdownMenu
          aria-label={t("account")}
          onAction={(key) =>
            key === "password" ? setChanging(true) : logout.mutate()
          }
        >
          <DropdownItem key="password">{t("change_password")}</DropdownItem>
          <DropdownItem key="logout">{t("sign_out")}</DropdownItem>
        </DropdownMenu>
      </Dropdown>
      {changing && <PasswordModal onClose={() => setChanging(false)} />}
    </>
  );
}

/** Shows the pages only to people who are logged in, if there are accounts. */
export function AppShell({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  const { data: session, isError } = useSession();

  if (session && (!session.login || session.account)) {
    return <Shell account={session.account}>{children}</Shell>;
  }

  return (
    <div className="flex min-h-screen flex-col items-center justify-center gap-4 bg-default-50 p-4 text-foreground">
      {session ? (
        <>
          <LoginPage
            key={session.setup ? "setup" : "login"}
            session={session}
          />
          <div className="flex items-center gap-2">
            <ThemeSwitch />
            <LanguageMenu className="flex" />
          </div>
        </>
      ) : isError ? (
        <Notice title={t("server_down")} tone="red">
          {t("loading_failed")}
        </Notice>
      ) : (
        <Spinner />
      )}
    </div>
  );
}

function Shell({
  account,
  children,
}: {
  account?: Account | null;
  children: ReactNode;
}) {
  const [navOpen, setNavOpen] = useState(false);
  const pathname = usePathname().replace(/(.)\/$/, "$1");
  const { t } = useTranslation();
  const isAdmin = account?.role === "admin";
  const nav = siteConfig.nav.filter((item) => isAdmin || !item.adminOnly);
  const active = siteConfig.nav.find((item) => item.href === pathname);

  // Close the mobile drawer whenever the route changes.
  useEffect(() => setNavOpen(false), [pathname]);

  return (
    <div className="relative flex h-screen w-full overflow-hidden bg-default-50 text-foreground">
      {/* scrim (mobile) */}
      <div
        aria-hidden
        className={clsx(
          "fixed inset-0 z-30 bg-black/40 transition-opacity lg:hidden",
          navOpen ? "opacity-100" : "pointer-events-none opacity-0",
        )}
        onClick={() => setNavOpen(false)}
      />

      <aside
        className={clsx(
          "fixed inset-y-0 left-0 z-40 flex w-64 shrink-0 flex-col border-r border-divider bg-background px-3.5 py-4 transition-[transform,visibility] duration-300 ease-out lg:visible lg:static lg:translate-x-0",
          navOpen ? "translate-x-0" : "invisible -translate-x-full",
        )}
      >
        <div className="flex items-center justify-between">
          <NextLink className="flex items-center gap-2.5 px-2 py-1" href="/">
            <span className="grid h-8 w-8 place-items-center rounded-lg bg-gradient-to-br from-primary to-[#7a4fe0] text-[15px] font-extrabold text-white">
              N
            </span>
            <span className="text-base font-bold">{siteConfig.name}</span>
          </NextLink>
          <button
            aria-label={t("close_menu")}
            className="grid h-9 w-9 place-items-center rounded-lg text-default-500 hover:bg-default-100 lg:hidden"
            type="button"
            onClick={() => setNavOpen(false)}
          >
            <svg {...stroke({ strokeWidth: 2 })}>
              <path d="M18 6 6 18M6 6l12 12" />
            </svg>
          </button>
        </div>

        <nav className="flex flex-col gap-0.5">
          <div className="px-2.5 pb-1.5 pt-4 text-[11px] font-semibold uppercase tracking-[0.12em] text-default-400">
            {t("monitoring")}
          </div>
          {nav.map((item) => (
            <NextLink
              key={item.href}
              aria-current={item === active ? "page" : undefined}
              className={clsx(
                "flex items-center gap-3 rounded-[9px] px-3 py-2.5 text-sm font-medium transition-colors",
                item === active
                  ? "bg-primary/10 font-semibold text-primary"
                  : "text-default-600 hover:bg-default-100",
              )}
              href={item.href}
            >
              {NAV_ICONS[item.href]}
              <span>{t(item.label)}</span>
            </NextLink>
          ))}
        </nav>

        <div className="flex-1" />

        <div className="flex items-center gap-2 sm:hidden">
          <ThemeSwitch />
          <LanguageMenu className="flex" />
        </div>
      </aside>

      <main className="flex min-w-0 flex-1 flex-col">
        <header className="flex h-16 shrink-0 items-center gap-3 border-b border-divider bg-background px-4 sm:px-6">
          <button
            aria-label={t("open_menu")}
            className="grid h-10 w-10 shrink-0 place-items-center rounded-[10px] border border-divider text-default-600 hover:bg-default-100 lg:hidden"
            type="button"
            onClick={() => setNavOpen(true)}
          >
            <svg {...stroke({ width: 20, height: 20, strokeWidth: 2 })}>
              <path d="M3 6h18M3 12h18M3 18h18" />
            </svg>
          </button>
          <div className="min-w-0">
            <div className="text-xs font-medium text-default-400">
              {t("monitoring")}
            </div>
            <h1 className="truncate text-[19px] font-bold leading-tight">
              {active && t(active.label)}
            </h1>
          </div>
          <div className="flex-1" />
          <ThemeSwitch className="hidden sm:flex" />
          <LanguageMenu className="hidden sm:flex" />
          {account && <AccountMenu account={account} />}
        </header>

        <div className="flex-1 overflow-auto p-4 sm:p-6">{children}</div>
      </main>
    </div>
  );
}

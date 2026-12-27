import "@/styles/globals.css";
import { Metadata } from "next";

import { Providers } from "./providers";

import { AppShell } from "@/components/app-shell";
import { siteConfig } from "@/config/site";

// Same fonts as Hephaestus, loaded by the browser; system fonts are the fallback.
const GOOGLE_FONTS_HREF =
  "https://fonts.googleapis.com/css2" +
  "?family=Noto+Sans+TC:wght@400;500;600;700" +
  "&family=JetBrains+Mono:wght@400;500;600" +
  "&display=swap";

export const metadata: Metadata = {
  title: siteConfig.name,
  description: siteConfig.description,
};

export default function RootLayout({
  children,
}: {
  children: React.ReactNode;
}) {
  return (
    <html suppressHydrationWarning lang="zh-Hant">
      <head>
        <link href="https://fonts.googleapis.com" rel="preconnect" />
        <link
          crossOrigin="anonymous"
          href="https://fonts.gstatic.com"
          rel="preconnect"
        />
        <link href={GOOGLE_FONTS_HREF} rel="stylesheet" />
      </head>
      <body className="min-h-screen bg-background font-sans antialiased">
        <Providers>
          <AppShell>{children}</AppShell>
        </Providers>
      </body>
    </html>
  );
}

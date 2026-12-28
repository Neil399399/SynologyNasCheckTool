"use client";

import * as React from "react";
import { HeroUIProvider } from "@heroui/react";
import {
  MutationCache,
  QueryCache,
  QueryClient,
  QueryClientProvider,
} from "@tanstack/react-query";
import { ThemeProvider } from "next-themes";
import { useRouter } from "next/navigation";
import { I18nextProvider } from "react-i18next";

import i18n from "./i18n";

import { SESSION_KEY, errorKey } from "@/lib/api";

/** An expired session shows the login page, whichever request noticed it. */
function createClient() {
  const onError = (error: Error) => {
    if (errorKey(error) === "login_required")
      client.invalidateQueries({ queryKey: SESSION_KEY });
  };
  const client = new QueryClient({
    defaultOptions: { queries: { retry: 1 } },
    queryCache: new QueryCache({ onError }),
    mutationCache: new MutationCache({ onError }),
  });

  return client;
}

export function Providers({ children }: { children: React.ReactNode }) {
  const router = useRouter();
  const [queryClient] = React.useState(createClient);

  return (
    <HeroUIProvider navigate={router.push}>
      <ThemeProvider attribute="class" defaultTheme="light">
        <I18nextProvider i18n={i18n}>
          <QueryClientProvider client={queryClient}>
            {children}
          </QueryClientProvider>
        </I18nextProvider>
      </ThemeProvider>
    </HeroUIProvider>
  );
}

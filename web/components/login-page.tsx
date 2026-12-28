"use client";

import { Button, Input } from "@heroui/react";
import React from "react";
import { useTranslation } from "react-i18next";

import { Notice } from "./notice";

import { siteConfig } from "@/config/site";
import { errorKey, useLogin } from "@/lib/api";
import { Session } from "@/types/session";

const MAX_LENGTH = 200;

/** Login, or the creation of the first account while there is none. */
export function LoginPage({ session }: { session: Session }) {
  const { t } = useTranslation();
  const setup = session.setup ?? false;
  const [name, setName] = React.useState("");
  const [password, setPassword] = React.useState("");
  const [repeated, setRepeated] = React.useState("");
  const login = useLogin(setup);
  const differs = setup && repeated !== "" && repeated !== password;
  const error = login.error ? errorKey(login.error) : null;

  const submit = (event: React.FormEvent) => {
    event.preventDefault();
    if (login.isPending || (setup && repeated !== password)) return;
    login.mutate({ name, password });
  };

  return (
    <div className="w-full max-w-sm rounded-2xl border border-divider bg-background p-6">
      <div className="mb-5 flex items-center gap-2.5">
        <span className="grid h-9 w-9 place-items-center rounded-lg bg-gradient-to-br from-primary to-[#7a4fe0] text-base font-extrabold text-white">
          N
        </span>
        <h1 className="text-lg font-bold">
          {setup ? t("setup_title") : siteConfig.name}
        </h1>
      </div>

      {setup && !session.can_setup ? (
        <Notice title={t("setup_elsewhere")} tone="amber">
          {t("setup_elsewhere_body")}
        </Notice>
      ) : (
        <form className="flex flex-col gap-4" onSubmit={submit}>
          {setup && (
            <p className="text-[13px] text-default-500">{t("setup_body")}</p>
          )}
          {error && <Notice title={t(`errors.${error}`)} tone="red" />}
          <Input
            isRequired
            autoComplete="username"
            label={t("account")}
            maxLength={MAX_LENGTH}
            value={name}
            variant="bordered"
            onValueChange={setName}
          />
          <Input
            isRequired
            autoComplete={setup ? "new-password" : "current-password"}
            description={setup ? t("password_rule") : undefined}
            label={t("password")}
            maxLength={MAX_LENGTH}
            minLength={setup ? 8 : undefined}
            type="password"
            value={password}
            variant="bordered"
            onValueChange={setPassword}
          />
          {setup && (
            <Input
              isRequired
              autoComplete="new-password"
              errorMessage={differs ? t("password_differs") : undefined}
              isInvalid={differs}
              label={t("password_repeat")}
              maxLength={MAX_LENGTH}
              type="password"
              value={repeated}
              variant="bordered"
              onValueChange={setRepeated}
            />
          )}
          <Button color="primary" isLoading={login.isPending} type="submit">
            {t(setup ? "setup_submit" : "sign_in")}
          </Button>
        </form>
      )}
    </div>
  );
}

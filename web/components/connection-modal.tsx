"use client";

import {
  Button,
  Input,
  Modal,
  ModalBody,
  ModalContent,
  ModalFooter,
  ModalHeader,
  Switch,
} from "@heroui/react";
import React from "react";
import { useTranslation } from "react-i18next";

import { Notice } from "./notice";
import { modalFooterClass } from "./tableStyles";

import { errorKey, useSaveConnection } from "@/lib/api";
import { ConnectionInput, NasStatus } from "@/types/backup";

const MAX_LENGTH = 200;
const TYPES = ["quickconnect", "lan"] as const;

/** Which field an error from the server belongs to; others show at the top. */
const ERROR_FIELD: Record<string, "company" | "address" | "user" | "password"> =
  {
    company_required: "company",
    user_required: "user",
    address_required: "address",
    address_invalid: "address",
    address_used: "address",
    quickconnect_invalid: "address",
    password_required: "password",
    password_again: "password",
  };

function initialValue(nas: NasStatus | null): ConnectionInput {
  const address = nas?.address;
  const lan = address?.type === "lan" ? address : null;

  return {
    company: nas?.company ?? "",
    location: nas?.location ?? "",
    type: address?.type ?? "quickconnect",
    address: address?.type === "quickconnect" ? address.id : (lan?.host ?? ""),
    port: lan?.port ?? 5001,
    insecure: lan?.insecure ?? false,
    user: nas?.user ?? "",
    password: "",
  };
}

/** Adds a connection, or edits `nas`. Mount it with a new `key` per opening. */
export function ConnectionModal({
  nas,
  onClose,
}: {
  nas: NasStatus | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [value, setValue] = React.useState(() => initialValue(nas));
  const [port, setPort] = React.useState(String(value.port));
  const [showPassword, setShowPassword] = React.useState(false);
  const save = useSaveConnection();

  const set = (change: Partial<ConnectionInput>) => {
    save.reset();
    setValue((old) => ({ ...old, ...change }));
  };
  const error = save.error ? errorKey(save.error) : null;
  const field = error ? ERROR_FIELD[error] : undefined;
  const invalid = (name: string) => ({
    isInvalid: field === name,
    errorMessage: field === name && error ? t(`errors.${error}`) : undefined,
  });
  const isLan = value.type === "lan";
  const portValid = !isLan || (Number(port) >= 1 && Number(port) <= 65535);

  const submit = (event: React.FormEvent) => {
    event.preventDefault();
    if (save.isPending || !portValid) return;
    save.mutate(
      { id: nas?.id, input: { ...value, port: Number(port) || 5001 } },
      { onSuccess: onClose },
    );
  };

  return (
    <Modal
      isOpen
      isDismissable={false}
      placement="top-center"
      scrollBehavior="inside"
      size="2xl"
      onClose={onClose}
    >
      <ModalContent>
        {/* The form keeps the modal's own scrolling layout. */}
        <form
          noValidate
          autoComplete="off"
          className="flex min-h-0 flex-1 flex-col"
          onSubmit={submit}
        >
          <ModalHeader className="border-b border-divider px-6 pb-4 pt-5">
            <h2 className="text-[18px] font-bold leading-snug">
              {t(nas ? "edit_connection" : "add_connection")}
            </h2>
          </ModalHeader>
          <ModalBody className="px-6 py-4">
            {error && !field && (
              <Notice title={t(`errors.${error}`)} tone="red" />
            )}
            <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
              <Input
                isRequired
                label={t("company")}
                maxLength={MAX_LENGTH}
                value={value.company}
                variant="bordered"
                onValueChange={(company) => set({ company })}
                {...invalid("company")}
              />
              <Input
                label={t("location")}
                maxLength={MAX_LENGTH}
                placeholder={t("location_placeholder")}
                value={value.location}
                variant="bordered"
                onValueChange={(location) => set({ location })}
              />

              <div className="sm:col-span-2">
                <div className="mb-1.5 text-[12.5px] font-medium text-default-600">
                  {t("connect_through")}
                </div>
                <div className="flex w-fit gap-0.5 rounded-[10px] bg-default-100 p-[3px]">
                  {TYPES.map((type) => (
                    <button
                      key={type}
                      aria-pressed={value.type === type}
                      className={[
                        "h-8 cursor-pointer whitespace-nowrap rounded-[7px] border-0 px-3 text-[13px] transition-all",
                        value.type === type
                          ? "bg-background font-semibold text-default-900 shadow-sm"
                          : "bg-transparent font-medium text-default-500 hover:text-default-700",
                      ].join(" ")}
                      type="button"
                      onClick={() =>
                        value.type !== type && set({ type, address: "" })
                      }
                    >
                      {t(`address_type.${type}`)}
                    </button>
                  ))}
                </div>
              </div>

              <Input
                isRequired
                className={isLan ? "" : "sm:col-span-2"}
                description={t(isLan ? "lan_hint" : "quickconnect_hint")}
                label={t(isLan ? "host" : "quickconnect_id")}
                maxLength={MAX_LENGTH}
                placeholder={isLan ? "192.168.1.10" : "quickconnect.to/ID"}
                value={value.address}
                variant="bordered"
                onValueChange={(address) => set({ address })}
                {...invalid("address")}
              />
              {isLan && (
                <Input
                  isRequired
                  description={t("port_hint")}
                  errorMessage={t("port_invalid")}
                  inputMode="numeric"
                  isInvalid={!portValid}
                  label={t("port")}
                  maxLength={5}
                  value={port}
                  variant="bordered"
                  onValueChange={(text) => {
                    save.reset();
                    setPort(text.replace(/\D/g, ""));
                  }}
                />
              )}
              {isLan && (
                <div className="sm:col-span-2">
                  <Switch
                    isSelected={value.insecure}
                    size="sm"
                    onValueChange={(insecure) => set({ insecure })}
                  >
                    <span className="text-[13px]">{t("skip_certificate")}</span>
                  </Switch>
                  <p className="mt-1 text-[12px] text-default-500">
                    {t("skip_certificate_hint")}
                  </p>
                </div>
              )}

              <Input
                isRequired
                autoComplete="off"
                description={t("user_hint")}
                label={t("user")}
                maxLength={MAX_LENGTH}
                value={value.user}
                variant="bordered"
                onValueChange={(user) => set({ user })}
                {...invalid("user")}
              />
              <Input
                // Stops the browser from filling in or offering to store it.
                autoComplete="new-password"
                description={nas ? t("password_keep") : undefined}
                endContent={
                  <button
                    className="shrink-0 text-[12px] font-medium text-primary"
                    type="button"
                    onClick={() => setShowPassword(!showPassword)}
                  >
                    {t(showPassword ? "hide" : "show")}
                  </button>
                }
                isRequired={!nas}
                label={t("password")}
                type={showPassword ? "text" : "password"}
                value={value.password}
                variant="bordered"
                onValueChange={(password) => set({ password })}
                {...invalid("password")}
              />
            </div>
          </ModalBody>
          <ModalFooter className={modalFooterClass}>
            <Button variant="bordered" onPress={onClose}>
              {t("cancel")}
            </Button>
            <Button color="primary" isLoading={save.isPending} type="submit">
              {t("save")}
            </Button>
          </ModalFooter>
        </form>
      </ModalContent>
    </Modal>
  );
}

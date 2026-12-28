"use client";

import {
  Button,
  Input,
  Modal,
  ModalBody,
  ModalContent,
  ModalFooter,
  ModalHeader,
} from "@heroui/react";
import React from "react";
import { useTranslation } from "react-i18next";

import { Notice } from "./notice";
import { modalFooterClass } from "./tableStyles";

import {
  errorKey,
  useChangePassword,
  useDeleteAccount,
  useSaveAccount,
} from "@/lib/api";
import { Account, Role, ROLES } from "@/types/session";

const MAX_LENGTH = 200;
const MIN_PASSWORD = 8;

function FormModal({
  title,
  error,
  busy,
  children,
  onClose,
  onSubmit,
}: {
  title: string;
  error: Error | null;
  busy: boolean;
  children: React.ReactNode;
  onClose: () => void;
  onSubmit: () => void;
}) {
  const { t } = useTranslation();

  return (
    <Modal
      isOpen
      isDismissable={false}
      placement="top-center"
      onClose={onClose}
    >
      <ModalContent>
        <form
          autoComplete="off"
          onSubmit={(event) => {
            event.preventDefault();
            if (!busy) onSubmit();
          }}
        >
          <ModalHeader>{title}</ModalHeader>
          <ModalBody className="gap-3.5 pb-4">
            {error && (
              <Notice title={t(`errors.${errorKey(error)}`)} tone="red" />
            )}
            {children}
          </ModalBody>
          <ModalFooter className={modalFooterClass}>
            <Button variant="bordered" onPress={onClose}>
              {t("cancel")}
            </Button>
            <Button color="primary" isLoading={busy} type="submit">
              {t("save")}
            </Button>
          </ModalFooter>
        </form>
      </ModalContent>
    </Modal>
  );
}

/** Adds an account, or changes the role and password of `account`. */
export function AccountModal({
  account,
  onClose,
}: {
  account: Account | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [name, setName] = React.useState(account?.name ?? "");
  const [password, setPassword] = React.useState("");
  const [showPassword, setShowPassword] = React.useState(false);
  const [role, setRole] = React.useState<Role>(account?.role ?? "maintainer");
  const save = useSaveAccount();

  return (
    <FormModal
      busy={save.isPending}
      error={save.error}
      title={t(account ? "edit_account" : "add_account")}
      onClose={onClose}
      onSubmit={() =>
        save.mutate(
          { id: account?.id, input: { name, password, role } },
          { onSuccess: onClose },
        )
      }
    >
      <Input
        autoComplete="off"
        isDisabled={account !== null}
        isRequired={account === null}
        label={t("account")}
        maxLength={MAX_LENGTH}
        value={name}
        variant="bordered"
        onValueChange={setName}
      />
      <Input
        autoComplete="new-password"
        description={t(account ? "account_password_keep" : "password_rule")}
        endContent={
          <button
            className="shrink-0 text-[12px] font-medium text-primary"
            type="button"
            onClick={() => setShowPassword(!showPassword)}
          >
            {t(showPassword ? "hide" : "show")}
          </button>
        }
        isRequired={account === null}
        label={t("password")}
        maxLength={MAX_LENGTH}
        minLength={MIN_PASSWORD}
        type={showPassword ? "text" : "password"}
        value={password}
        variant="bordered"
        onValueChange={setPassword}
      />
      <fieldset className="flex flex-col gap-2">
        <legend className="mb-1.5 text-[12.5px] font-medium text-default-600">
          {t("permission")}
        </legend>
        {ROLES.map((option) => (
          <label
            key={option}
            className="grid cursor-pointer grid-cols-[auto_1fr] items-start gap-x-2.5 rounded-xl border border-divider px-3 py-2.5 has-[:checked]:border-primary has-[:checked]:bg-primary/5"
            htmlFor={`role-${option}`}
          >
            <input
              checked={role === option}
              className="mt-1 accent-primary"
              id={`role-${option}`}
              name="role"
              type="radio"
              onChange={() => setRole(option)}
            />
            <span className="text-[13.5px] font-semibold">
              {t(`role.${option}`)}
            </span>
            <span className="col-start-2 text-[12px] text-default-500">
              {t(`role_body.${option}`)}
            </span>
          </label>
        ))}
      </fieldset>
    </FormModal>
  );
}

export function DeleteAccountModal({
  account,
  onClose,
}: {
  account: Account;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const remove = useDeleteAccount();

  return (
    <Modal isOpen placement="center" size="sm" onClose={onClose}>
      <ModalContent>
        <ModalHeader>{t("delete_account")}</ModalHeader>
        <ModalBody>
          {remove.error && (
            <Notice title={t(`errors.${errorKey(remove.error)}`)} tone="red" />
          )}
          <p className="text-sm text-default-600">{t("delete_account_body")}</p>
          <p className="break-words text-sm font-medium">{account.name}</p>
        </ModalBody>
        <ModalFooter>
          <Button variant="flat" onPress={onClose}>
            {t("cancel")}
          </Button>
          <Button
            color="danger"
            isLoading={remove.isPending}
            onPress={() => remove.mutate(account.id, { onSuccess: onClose })}
          >
            {t("delete")}
          </Button>
        </ModalFooter>
      </ModalContent>
    </Modal>
  );
}

/** For the person's own password. */
export function PasswordModal({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation();
  const [current, setCurrent] = React.useState("");
  const [password, setPassword] = React.useState("");
  const [repeated, setRepeated] = React.useState("");
  const change = useChangePassword();
  const differs = repeated !== "" && repeated !== password;

  return (
    <FormModal
      busy={change.isPending}
      error={change.error}
      title={t("change_password")}
      onClose={onClose}
      onSubmit={() => {
        if (repeated === password)
          change.mutate({ current, password }, { onSuccess: onClose });
      }}
    >
      <Input
        isRequired
        autoComplete="current-password"
        label={t("current_password")}
        maxLength={MAX_LENGTH}
        type="password"
        value={current}
        variant="bordered"
        onValueChange={setCurrent}
      />
      <Input
        isRequired
        autoComplete="new-password"
        description={t("password_rule")}
        label={t("new_password")}
        maxLength={MAX_LENGTH}
        minLength={MIN_PASSWORD}
        type="password"
        value={password}
        variant="bordered"
        onValueChange={setPassword}
      />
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
    </FormModal>
  );
}

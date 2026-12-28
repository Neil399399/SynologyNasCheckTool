"use client";

import { Spinner } from "@heroui/react";
import React from "react";
import { useTranslation } from "react-i18next";

import { AccountModal, DeleteAccountModal } from "@/components/account-modals";
import { EditIcon, TrashIcon } from "@/components/icons";
import { Notice } from "@/components/notice";
import { StatusBadge } from "@/components/status-badge";
import { rowActionClass, rowActionDangerClass } from "@/components/tableStyles";
import { errorKey, useAccounts, useSession } from "@/lib/api";
import { Account, ROLES } from "@/types/session";

type Dialog = { type: "add" } | { type: "edit" | "delete"; account: Account };

export default function AccountsPage() {
  const { t } = useTranslation();
  const { data: session } = useSession();
  const { data, error, isLoading } = useAccounts();
  const [dialog, setDialog] = React.useState<Dialog | null>(null);
  const close = () => setDialog(null);
  const own = session?.account?.id;

  if (isLoading) {
    return (
      <div className="flex h-48 items-center justify-center">
        <Spinner />
      </div>
    );
  }

  if (error) {
    return <Notice title={t(`errors.${errorKey(error)}`)} tone="red" />;
  }

  return (
    <div className="flex max-w-3xl flex-col gap-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <dl className="flex flex-col gap-1 text-[13px] text-default-600">
          {ROLES.map((role) => (
            <div key={role}>
              <dt className="inline font-semibold">{t(`role.${role}`)}</dt>
              <dd className="inline">
                {": "}
                {t(`role_body.${role}`)}
              </dd>
            </div>
          ))}
        </dl>
        <button
          className="flex h-10 shrink-0 items-center rounded-[10px] bg-primary px-4 text-[13.5px] font-semibold text-white hover:bg-primary-600"
          type="button"
          onClick={() => setDialog({ type: "add" })}
        >
          {t("add_account")}
        </button>
      </div>

      <ul className="divide-y divide-divider rounded-2xl border border-divider bg-background shadow-[0_1px_2px_rgba(20,20,40,0.05)]">
        {data?.map((account) => (
          <li key={account.id} className="flex items-center gap-3 px-4 py-3">
            <div className="min-w-0 flex-1 text-[13.5px] font-semibold text-default-800 [overflow-wrap:anywhere]">
              {account.name}
              {account.id === own && (
                <span className="ml-1.5 font-normal text-default-500">
                  {t("own_account")}
                </span>
              )}
            </div>
            <StatusBadge
              label={t(`role.${account.role}`)}
              tone={account.role === "admin" ? "green" : "gray"}
            />
            <div className="flex gap-0.5">
              <button
                aria-label={`${t("edit")} ${account.name}`}
                className={rowActionClass}
                title={t("edit")}
                type="button"
                onClick={() => setDialog({ type: "edit", account })}
              >
                <EditIcon size={16} />
              </button>
              <button
                aria-label={`${t("delete")} ${account.name}`}
                className={rowActionDangerClass}
                disabled={account.id === own}
                title={t("delete")}
                type="button"
                onClick={() => setDialog({ type: "delete", account })}
              >
                <TrashIcon size={16} />
              </button>
            </div>
          </li>
        ))}
      </ul>

      {(dialog?.type === "add" || dialog?.type === "edit") && (
        <AccountModal
          account={dialog.type === "edit" ? dialog.account : null}
          onClose={close}
        />
      )}
      {dialog?.type === "delete" && (
        <DeleteAccountModal account={dialog.account} onClose={close} />
      )}
    </div>
  );
}

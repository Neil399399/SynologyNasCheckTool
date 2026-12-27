"use client";

import {
  Button,
  Modal,
  ModalBody,
  ModalContent,
  ModalFooter,
  ModalHeader,
} from "@heroui/react";
import React from "react";
import { useTranslation } from "react-i18next";

import { HealthBadges } from "./backup-table";
import { DsmLink } from "./dsm-link";
import { StatusBadge } from "./status-badge";
import { modalFooterClass } from "./tableStyles";

import { formatRelative, formatTime, siteLabel } from "@/lib/format";
import { OUTCOME_TONE } from "@/lib/health";
import { Address, BackupTask } from "@/types/backup";

function Field({
  label,
  children,
}: {
  label: string;
  children: React.ReactNode;
}) {
  return (
    <div className="min-w-0">
      <div className="text-[11px] font-medium uppercase tracking-wide text-default-500">
        {label}
      </div>
      <div className="break-words text-[13.5px] text-default-800">
        {children}
      </div>
    </div>
  );
}

interface TaskModalProps {
  task: BackupTask | null;
  now: number;
  /** Of the NAS the task runs on. */
  address?: Address;
  onClose: () => void;
}

export function TaskModal({ task, now, address, onClose }: TaskModalProps) {
  const { t, i18n } = useTranslation();
  const time = (value: number | null, missing: string) =>
    value
      ? `${formatTime(value)} (${formatRelative(value, now, i18n.language)})`
      : t(missing);

  return (
    <Modal
      isOpen={task !== null}
      scrollBehavior="inside"
      size="2xl"
      onClose={onClose}
    >
      <ModalContent>
        {task && (
          <>
            <ModalHeader className="flex flex-wrap items-center gap-3 border-b border-divider pr-12">
              <div className="min-w-0">
                <div className="break-words text-[17px] font-bold">
                  {task.name}
                </div>
                <div className="text-[12.5px] font-normal text-default-500">
                  {siteLabel(task)} · {t(task.source)}
                  {task.kind && ` · ${t(`kind.${task.kind}`)}`}
                </div>
              </div>
              <HealthBadges task={task} />
            </ModalHeader>
            <ModalBody className="gap-5 py-5">
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
                <Field label={t("last_result")}>
                  {t(`outcome.${task.outcome}`)}
                </Field>
                <Field label={t("raw_code")}>
                  <span className="font-mono">{task.raw_code || "—"}</span>
                </Field>
                <Field label={t("last_success")}>
                  {time(
                    task.last_success,
                    task.last_success_known ? "none_found" : "cannot_determine",
                  )}
                </Field>
                <Field label={t("last_run")}>
                  {time(task.last_run, "none")}
                </Field>
                <Field label={t("next_run")}>
                  {time(task.next_run, "not_scheduled")}
                </Field>
                <Field label={t("overdue_limit")}>
                  {t("hours", { count: task.overdue_limit_hours })}
                </Field>
              </div>

              {task.devices.length > 0 && (
                <div>
                  <h3 className="mb-2 text-[13px] font-bold">{t("devices")}</h3>
                  <ul className="divide-y divide-divider rounded-xl border border-divider">
                    {task.devices.map((device, index) => (
                      <li
                        key={index}
                        className="flex flex-wrap items-center gap-x-3 gap-y-1 px-3.5 py-2.5"
                      >
                        <span className="min-w-0 flex-1 break-words text-[13.5px] font-semibold">
                          {device.name}
                        </span>
                        <span className="text-[12px] text-default-500">
                          {t("last_success")}{" "}
                          {device.last_success
                            ? formatTime(device.last_success)
                            : t("cannot_determine")}
                        </span>
                        <StatusBadge
                          label={
                            device.outcome
                              ? t(`outcome.${device.outcome}`)
                              : t("cannot_determine")
                          }
                          tone={
                            device.outcome
                              ? OUTCOME_TONE[device.outcome]
                              : "gray"
                          }
                        />
                      </li>
                    ))}
                  </ul>
                </div>
              )}

              {task.messages.length > 0 && (
                <div>
                  <h3 className="mb-2 text-[13px] font-bold">
                    {t("messages")}
                  </h3>
                  <ul className="flex flex-col gap-1.5 rounded-xl bg-default-100 p-3 font-mono text-[12px] text-default-700">
                    {task.messages.map((message, index) => (
                      <li key={index} className="break-all">
                        {message}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </ModalBody>
            <ModalFooter
              className={`${modalFooterClass} items-center justify-between`}
            >
              {address && (
                <DsmLink
                  address={address}
                  className="text-[13.5px] font-medium"
                >
                  {t("open_dsm")}
                </DsmLink>
              )}
              <Button className="ml-auto" variant="bordered" onPress={onClose}>
                {t("close")}
              </Button>
            </ModalFooter>
          </>
        )}
      </ModalContent>
    </Modal>
  );
}

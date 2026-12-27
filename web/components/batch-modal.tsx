"use client";

import {
  Button,
  Modal,
  ModalBody,
  ModalContent,
  ModalFooter,
  ModalHeader,
  Switch,
} from "@heroui/react";
import React from "react";
import { useTranslation } from "react-i18next";

import { TrashIcon } from "./icons";
import { Notice } from "./notice";
import { modalFooterClass, rowActionDangerClass } from "./tableStyles";

import { errorKey, rowErrors, useAddConnections } from "@/lib/api";
import {
  addressType,
  BATCH_COLUMNS,
  BatchColumn,
  BatchRow,
  emptyRow,
  isEmpty,
  parseCells,
  pasteCells,
} from "@/lib/batch";

const FIRST_ROWS = 3;

/** Adds several connections at once, typed in or pasted from a spreadsheet. */
export function BatchModal({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation();
  const [rows, setRows] = React.useState<BatchRow[]>(() =>
    Array.from({ length: FIRST_ROWS }, emptyRow),
  );
  /** By index in `rows`. */
  const [errors, setErrors] = React.useState<Record<number, string>>({});
  const [insecure, setInsecure] = React.useState(false);
  const [showPasswords, setShowPasswords] = React.useState(false);
  const save = useAddConnections();

  const filled = rows.flatMap((row, index) => (isEmpty(row) ? [] : [index]));
  const hasLan = filled.some((i) => addressType(rows[i].address) === "lan");
  const error = save.error ? errorKey(save.error) : null;

  const setCell = (index: number, column: BatchColumn, value: string) => {
    setRows(
      rows.map((row, i) => (i === index ? { ...row, [column]: value } : row)),
    );
    setErrors(({ [index]: _, ...others }) => others);
  };

  const paste = (event: React.ClipboardEvent, row: number, column: number) => {
    const text = event.clipboardData.getData("text/plain");

    // A plain value goes into the cell as usual.
    if (!/[\t\n\r]/.test(text)) return;
    event.preventDefault();
    setRows(pasteCells(rows, parseCells(text), row, column));
    setErrors({});
    save.reset();
  };

  const removeRow = (index: number) => {
    setRows(rows.filter((_, i) => i !== index));
    // The remaining errors would point at the wrong rows.
    setErrors({});
    save.reset();
  };

  const submit = (event: React.FormEvent) => {
    event.preventDefault();
    if (save.isPending || filled.length === 0) return;
    setErrors({});
    save.mutate(
      filled.map((index) => ({
        ...rows[index],
        type: addressType(rows[index].address),
        port: 5001,
        insecure,
      })),
      {
        onSuccess: onClose,
        onError: (failure) =>
          setErrors(
            Object.fromEntries(
              Object.entries(rowErrors(failure)).map(([row, key]) => [
                filled[Number(row)],
                key,
              ]),
            ),
          ),
      },
    );
  };

  return (
    <Modal
      isOpen
      isDismissable={false}
      placement="top-center"
      scrollBehavior="inside"
      size="5xl"
      onClose={onClose}
    >
      <ModalContent>
        <form
          noValidate
          autoComplete="off"
          className="flex min-h-0 flex-1 flex-col"
          onSubmit={submit}
        >
          <ModalHeader className="flex flex-col gap-1 border-b border-divider px-6 pb-4 pt-5">
            <h2 className="text-[18px] font-bold leading-snug">
              {t("batch_title")}
            </h2>
            <p className="text-[12.5px] font-normal text-default-500">
              {t("batch_hint")}
            </p>
          </ModalHeader>
          <ModalBody className="gap-4 px-6 py-4">
            {error && (
              <Notice
                title={t(
                  error === "rows_invalid" ? "batch_failed" : `errors.${error}`,
                )}
                tone="red"
              />
            )}
            <div className="overflow-x-auto rounded-xl border border-divider">
              <table className="w-full min-w-[800px] border-collapse text-[13px]">
                <thead>
                  <tr className="bg-default-100 text-left text-[11.5px] text-default-500">
                    <th className="w-9" />
                    {BATCH_COLUMNS.map((column) => (
                      <th key={column} className="px-2.5 py-2 font-semibold">
                        {t(column)}
                        {column !== "location" && (
                          <span className="text-danger"> *</span>
                        )}
                      </th>
                    ))}
                    <th className="w-11" />
                  </tr>
                </thead>
                <tbody>
                  {rows.map((row, index) => (
                    <React.Fragment key={index}>
                      <tr
                        className={`border-t border-divider ${errors[index] ? "bg-danger-50" : ""}`}
                      >
                        <td className="text-center text-[12px] text-default-400">
                          {index + 1}
                        </td>
                        {BATCH_COLUMNS.map((column, position) => (
                          <td
                            key={column}
                            className="border-l border-divider p-0"
                          >
                            <input
                              aria-invalid={errors[index] !== undefined}
                              aria-label={t("cell_label", {
                                column: t(column),
                                row: index + 1,
                              })}
                              autoComplete={
                                column === "password" ? "new-password" : "off"
                              }
                              className="h-10 w-full bg-transparent px-2.5 text-default-800 outline-none focus:ring-2 focus:ring-inset focus:ring-primary"
                              maxLength={200}
                              type={
                                column === "password" && !showPasswords
                                  ? "password"
                                  : "text"
                              }
                              value={row[column]}
                              onChange={(event) =>
                                setCell(index, column, event.target.value)
                              }
                              onPaste={(event) => paste(event, index, position)}
                            />
                          </td>
                        ))}
                        <td className="px-1.5">
                          <button
                            aria-label={t("remove_row", { row: index + 1 })}
                            className={rowActionDangerClass}
                            disabled={rows.length === 1}
                            type="button"
                            onClick={() => removeRow(index)}
                          >
                            <TrashIcon size={16} />
                          </button>
                        </td>
                      </tr>
                      {errors[index] && (
                        <tr className="bg-danger-50">
                          <td />
                          <td
                            className="px-2.5 pb-2 text-[12px] font-medium text-danger"
                            colSpan={BATCH_COLUMNS.length + 1}
                          >
                            {t(`errors.${errors[index]}`)}
                          </td>
                        </tr>
                      )}
                    </React.Fragment>
                  ))}
                </tbody>
              </table>
            </div>
            <div className="flex flex-wrap gap-4 text-[13px] font-medium text-primary">
              <button
                type="button"
                onClick={() => setRows([...rows, emptyRow()])}
              >
                + {t("add_row")}
              </button>
              <button
                type="button"
                onClick={() => setShowPasswords(!showPasswords)}
              >
                {t(showPasswords ? "hide_passwords" : "show_passwords")}
              </button>
            </div>
            <div className="flex flex-col gap-1 text-[12px] text-default-500">
              <p>{t("batch_address_hint")}</p>
              <p>QuickConnect: {t("quickconnect_hint")}</p>
              <p>
                {t("user")}: {t("user_hint")}
              </p>
            </div>
            {hasLan && (
              <div>
                <Switch
                  isSelected={insecure}
                  size="sm"
                  onValueChange={setInsecure}
                >
                  <span className="text-[13px]">{t("batch_certificate")}</span>
                </Switch>
                <p className="mt-1 text-[12px] text-default-500">
                  {t("skip_certificate_hint")}
                </p>
              </div>
            )}
          </ModalBody>
          <ModalFooter className={modalFooterClass}>
            <Button variant="bordered" onPress={onClose}>
              {t("cancel")}
            </Button>
            <Button
              color="primary"
              isDisabled={filled.length === 0}
              isLoading={save.isPending}
              type="submit"
            >
              {t("save_count", { count: filled.length })}
            </Button>
          </ModalFooter>
        </form>
      </ModalContent>
    </Modal>
  );
}

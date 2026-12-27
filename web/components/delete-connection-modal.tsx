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

import { Notice } from "./notice";

import { errorKey, useDeleteConnection } from "@/lib/api";
import { siteLabel } from "@/lib/format";
import { NasStatus } from "@/types/backup";

export function DeleteConnectionModal({
  nas,
  onClose,
}: {
  nas: NasStatus;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const remove = useDeleteConnection();

  return (
    <Modal isOpen placement="center" size="sm" onClose={onClose}>
      <ModalContent>
        <ModalHeader>{t("delete_connection")}</ModalHeader>
        <ModalBody>
          {remove.error && (
            <Notice title={t(`errors.${errorKey(remove.error)}`)} tone="red" />
          )}
          <p className="text-sm text-default-600">
            {t("delete_connection_body")}
          </p>
          <p className="break-words text-sm font-medium">{siteLabel(nas)}</p>
        </ModalBody>
        <ModalFooter>
          <Button variant="flat" onPress={onClose}>
            {t("cancel")}
          </Button>
          <Button
            color="danger"
            isLoading={remove.isPending}
            onPress={() => remove.mutate(nas.id, { onSuccess: onClose })}
          >
            {t("delete")}
          </Button>
        </ModalFooter>
      </ModalContent>
    </Modal>
  );
}

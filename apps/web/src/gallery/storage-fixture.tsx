import { useState } from "react";
import type { ArchiveRef } from "../ui/archive-rules";
import { StorageSection } from "../ui/settings/storage-section";
import { noop } from "./fixtures";
import type { BackupGroupProps } from "../ui/settings/backup-group";
import { ARCHIVE_LISTING, ARCHIVED_CHAT, ARCHIVED_CHAT_UNIT, BACKUP_TAKEN, FIXTURE_NOW, STORAGE, UNINSTALL_PLAN } from "./settings-fixtures";

const BACKUP_STATES: Readonly<Record<"taken" | "running", BackupGroupProps["backup"]>> = { taken: { status: "ready", data: BACKUP_TAKEN }, running: { status: "loading" } };

export function StorageFixture({ isArchiveOpen = false, backup }: { isArchiveOpen?: boolean; backup?: keyof typeof BACKUP_STATES }) {
  const [isRemovingData, setIsRemovingData] = useState(true);
  const [limit, setLimit] = useState(STORAGE.regenerable_limit_bytes);
  const [openRef, setOpenRef] = useState<ArchiveRef | null>(isArchiveOpen ? { kind: ARCHIVED_CHAT_UNIT.kind, id: ARCHIVED_CHAT_UNIT.id } : null);
  return (
    <StorageSection
      storage={{ status: "ready", data: { ...STORAGE, regenerable_limit_bytes: limit } }}
      onSetLimit={setLimit}
      onClear={noop}
      onRetry={noop}
      archive={{
        archive: { status: "ready", data: ARCHIVE_LISTING },
        openItem: openRef?.id === ARCHIVED_CHAT_UNIT.id ? { status: "ready", data: ARCHIVED_CHAT } : { status: "loading" },
        openRef,
        isBusy: false,
        now: FIXTURE_NOW,
        timeZone: "UTC",
        onOpen: setOpenRef,
        onMore: noop,
        onDelete: noop,
        onRetry: noop,
        onRetryItem: noop,
      }}
      backup={
        backup && {
          plan: { status: "ready", data: isRemovingData ? UNINSTALL_PLAN : { ...UNINSTALL_PLAN, remove_data: false, removes: UNINSTALL_PLAN.removes.slice(0, 1), keeps: [{ path: UNINSTALL_PLAN.state_dir, why: "all engine data stays" }] } },
          backup: BACKUP_STATES[backup],
          isRemovingData,
          isBusy: backup === "running",
          onBackUp: noop,
          onUninstall: noop,
          onRemoveDataChange: setIsRemovingData,
          onRetryPlan: noop,
        }
      }
    />
  );
}

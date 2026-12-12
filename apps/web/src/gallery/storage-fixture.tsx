import { useState } from "react";
import type { ArchiveRef } from "../ui/archive-rules";
import { StorageSection } from "../ui/settings/storage-section";
import { noop } from "./fixtures";
import { ARCHIVE_LISTING, ARCHIVED_CHAT, ARCHIVED_CHAT_UNIT, FIXTURE_NOW, STORAGE } from "./settings-fixtures";

export function StorageFixture({ isArchiveOpen = false }: { isArchiveOpen?: boolean }) {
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
    />
  );
}

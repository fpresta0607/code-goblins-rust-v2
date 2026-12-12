import { Icon } from "../../Icon";
import type { StorageReport } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { formatSize } from "../figure-format";
import { IconButton } from "../icon-button";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { SettingRow } from "../setting-row";
import { StateLine } from "../state-line";
import { DEFAULT_STORAGE_LIMIT_BYTES, diskWarning, nextStorageLimit, regenerableBytes, storageBars } from "../storage-rules";
import { BarList } from "../stream/bar-list";
import { TextButton } from "../text-button";
import { settingRow } from "../settings-sections";
import { ArchiveList, type ArchiveListProps } from "./archive-list";
import { BackupGroup, type BackupGroupProps } from "./backup-group";

type StorageSectionProps = {
  storage: Loadable<StorageReport>;
  failure?: string;
  onSetLimit: (bytes: number) => void;
  onClear: () => void;
  onRetry: () => void;
  archive?: ArchiveListProps;
  backup?: BackupGroupProps;
};

/** What Goblins holds on disk by kind, the limit for data that can be rebuilt, and one press to clear that data. */
export function StorageSection({ storage, failure, onSetLimit, onClear, onRetry, archive, backup }: StorageSectionProps) {
  return (
    <>
      <Loaded state={storage} unavailable="Storage is not reported yet" onRetry={onRetry}>
        {(report) => {
          const bars = storageBars(report);
          const regenerable = regenerableBytes(report);
          const lower = nextStorageLimit(report.regenerable_limit_bytes, "down");
          const higher = nextStorageLimit(report.regenerable_limit_bytes, "up");
          const warning = diskWarning(report);
          return (
            <>
              <BarList isWide label={`Disk use: ${bars.map((bar) => `${bar.label} ${bar.value}`).join(", ")}`} bars={bars} />
              {warning?.isFull && <StateLine kind="error" text={warning.label} />}
              {warning && !warning.isFull && <StateLine kind="note" text={warning.label} />}
              <SettingRow {...settingRow("storage-limit")} onReset={report.regenerable_limit_bytes === DEFAULT_STORAGE_LIMIT_BYTES ? undefined : () => onSetLimit(DEFAULT_STORAGE_LIMIT_BYTES)}>
                <IconButton icon="minus" label="Lower limit" disabled={lower === null} onClick={lower === null ? undefined : () => onSetLimit(lower)} />
                <span className="font-semibold whitespace-nowrap">{formatSize(report.regenerable_limit_bytes)}</span>
                <IconButton icon="plus" label="Raise limit" disabled={higher === null} onClick={higher === null ? undefined : () => onSetLimit(higher)} />
              </SettingRow>
              <AccountLine lead={<Icon name="database" className="mx-1 size-icon-lg text-muted" />} name={`${formatSize(regenerable)} can be rebuilt`}>
                <TextButton disabled={regenerable === 0} onClick={onClear}>
                  Clear now
                </TextButton>
              </AccountLine>
            </>
          );
        }}
      </Loaded>
      {failure && <StateLine kind="error" text={failure} />}
      {archive && <ArchiveList {...archive} />}
      {backup && <BackupGroup {...backup} isBusy={backup.isBusy || !!backup.uninstallReceipt} />}
    </>
  );
}

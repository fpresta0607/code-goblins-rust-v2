import { Icon } from "../../Icon";
import type { StorageReport } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { CardFoot } from "../cards/card-foot";
import { formatSize } from "../figure-format";
import { IconButton } from "../icon-button";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { diskWarning, nextStorageLimit, regenerableBytes, storageBars } from "../storage-rules";
import { BarList } from "../stream/bar-list";
import { TextButton } from "../text-button";

type StorageSectionProps = {
  storage: Loadable<StorageReport>;
  failure?: string;
  onSetLimit: (bytes: number) => void;
  onClear: () => void;
  onRetry: () => void;
};

/** What Goblins holds on disk by kind, the limit for data that can be rebuilt, and one press to clear that data. */
export function StorageSection({ storage, failure, onSetLimit, onClear, onRetry }: StorageSectionProps) {
  return (
    <ListGroup label="Storage">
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
              <AccountLine
                lead={<Icon name="gauge" className="mx-1 size-icon-lg text-muted" />}
                name={`${formatSize(report.regenerable_limit_bytes)} limit`}
                detail={`${formatSize(regenerable)} can be rebuilt`}
              >
                <span className="flex gap-1">
                  <IconButton icon="minus" label="Lower limit" disabled={lower === null} onClick={lower === null ? undefined : () => onSetLimit(lower)} />
                  <IconButton icon="plus" label="Raise limit" disabled={higher === null} onClick={higher === null ? undefined : () => onSetLimit(higher)} />
                </span>
              </AccountLine>
              <CardFoot>
                <span className="flex-1" />
                <TextButton disabled={regenerable === 0} onClick={onClear}>
                  Clear now
                </TextButton>
              </CardFoot>
            </>
          );
        }}
      </Loaded>
      {failure && <StateLine kind="error" text={failure} />}
    </ListGroup>
  );
}

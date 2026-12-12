import { useState } from "react";
import { Icon } from "../../Icon";
import type { Archived, ArchivedTurn, ArchivedUnit } from "../../settings-api";
import {
  archivedTitle,
  archiveDetail,
  archiveEntries,
  archiveName,
  canDeleteMonth,
  deleteConfirmText,
  isOpenUnit,
  turnLine,
  turnReply,
  turnText,
  type ArchiveListing,
  type ArchiveRef,
} from "../archive-rules";
import { AccountLine } from "../cards/account-line";
import { IconButton } from "../icon-button";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";

export type ArchiveListProps = {
  archive: Loadable<ArchiveListing>;
  openItem: Loadable<Archived>;
  openRef: ArchiveRef | null;
  failure?: string;
  isBusy: boolean;
  now: number;
  timeZone?: string;
  onOpen: (ref: ArchiveRef | null) => void;
  onMore: () => void;
  onDelete: (throughMonth: string) => void;
  onRetry: () => void;
  onRetryItem: () => void;
};

export function ArchiveList({ archive, openItem, openRef, failure, isBusy, now, timeZone, onOpen, onMore, onDelete, onRetry, onRetryItem }: ArchiveListProps) {
  return (
    <ListGroup label="Archived chats">
      <Loaded state={archive} unavailable="The archive is not reported yet" onRetry={onRetry}>
        {(listing) => {
          const { entries, hasMore } = archiveEntries(listing);
          if (entries.length === 0 && !hasMore) return <StateLine kind="note" text="No archived chats" />;
          return (
            <>
              {entries.map((unit) => (
                <ArchiveRow
                  key={`${unit.kind}:${unit.id}`}
                  unit={unit}
                  item={isOpenUnit(unit, openRef) ? openItem : null}
                  isBusy={isBusy}
                  now={now}
                  timeZone={timeZone}
                  onToggle={() => onOpen(isOpenUnit(unit, openRef) ? null : { kind: unit.kind, id: unit.id })}
                  onDelete={() => onDelete(unit.month)}
                  onRetry={onRetryItem}
                />
              ))}
              {hasMore && (
                <div className="flex">
                  <TextButton disabled={isBusy} onClick={onMore}>
                    Show more
                  </TextButton>
                </div>
              )}
            </>
          );
        }}
      </Loaded>
      {failure && <StateLine kind="error" text={failure} />}
    </ListGroup>
  );
}

type ArchiveRowProps = {
  unit: ArchivedUnit;
  item: Loadable<Archived> | null;
  isBusy: boolean;
  now: number;
  timeZone?: string;
  onToggle: () => void;
  onDelete: () => void;
  onRetry: () => void;
};

function ArchiveRow({ unit, item, isBusy, now, timeZone, onToggle, onDelete, onRetry }: ArchiveRowProps) {
  return (
    <>
      <AccountLine
        lead={<Icon name={unit.kind === "turns" ? "crown" : "comment"} className="mx-1 size-icon-lg text-muted" />}
        name={archiveName(unit)}
        detail={archiveDetail(unit, timeZone)}
        isOpen={item !== null}
        onSelect={onToggle}
      />
      {item !== null && <ArchivedItem unit={unit} item={item} isBusy={isBusy} now={now} timeZone={timeZone} onDelete={onDelete} onRetry={onRetry} />}
    </>
  );
}

type ArchivedItemProps = Omit<ArchiveRowProps, "item" | "onToggle"> & { item: Loadable<Archived> };

function ArchivedItem({ unit, item, isBusy, now, timeZone, onDelete, onRetry }: ArchivedItemProps) {
  return (
    <div className="flex gap-3 pb-2">
      <span className="mx-1 w-icon-lg flex-none" />
      <div className="grid min-w-0 flex-1 gap-2">
        <Loaded state={item} unavailable="No longer in the archive" onRetry={onRetry}>
          {(archived) => <ArchivedMessages archived={archived} timeZone={timeZone} />}
        </Loaded>
        {canDeleteMonth(unit.month, now) && <DeleteArchive month={unit.month} isBusy={isBusy} onDelete={onDelete} />}
      </div>
    </div>
  );
}

function ArchivedMessages({ archived, timeZone }: { archived: Archived; timeZone?: string }) {
  const title = archivedTitle(archived);
  return (
    <>
      {title && <p className="font-semibold wrap-anywhere">{title}</p>}
      {archived.turns.length === 0 ? (
        <StateLine kind="note" text="No messages kept" />
      ) : (
        <ol aria-label="Messages" className="grid gap-3">
          {archived.turns.map((turn) => (
            <li key={turn.id} className="grid gap-1">
              <p className={turnText(turn) === null ? "text-muted" : "whitespace-pre-wrap wrap-anywhere"}>{turnText(turn) ?? "Empty message"}</p>
              <span className="text-xs text-muted">{turnLine(turn, timeZone)}</span>
              {turn.error && <span className="text-xs text-danger wrap-anywhere">{turn.error}</span>}
              <ArchivedReply archived={archived} turn={turn} />
            </li>
          ))}
        </ol>
      )}
    </>
  );
}

function ArchivedReply({ archived, turn }: { archived: Archived; turn: ArchivedTurn }) {
  const reply = turnReply(archived, turn);
  if (reply === null) return null;
  return (
    <div role="group" aria-label="Reply" className="grid gap-1 pt-1">
      <span className="text-xs text-muted">Reply</span>
      {reply.messages.map((message, index) => (
        <p key={index} className="whitespace-pre-wrap wrap-anywhere">
          {message}
        </p>
      ))}
      {reply.cut && <span className="text-xs text-muted wrap-anywhere">{reply.cut}</span>}
    </div>
  );
}

function DeleteArchive({ month, isBusy, onDelete }: { month: string; isBusy: boolean; onDelete: () => void }) {
  const [isConfirming, setIsConfirming] = useState(false);
  const text = deleteConfirmText(month);
  if (!isConfirming) {
    return (
      <div className="flex justify-end">
        <IconButton icon="trash" label={text.label} disabled={isBusy} onClick={() => setIsConfirming(true)} />
      </div>
    );
  }
  return (
    <div role="group" aria-label="Confirm delete" className="grid gap-2">
      <div className="flex items-start gap-2">
        <Icon name="warning" className="mt-1 flex-none text-danger" />
        <span className="min-w-0">
          <span className="block font-semibold">{text.title}</span>
          <span className="block text-xs text-muted">{text.line}</span>
        </span>
      </div>
      <div className="flex justify-end gap-1">
        <TextButton autoFocus onClick={() => setIsConfirming(false)}>
          Cancel
        </TextButton>
        <TextButton
          disabled={isBusy}
          onClick={() => {
            setIsConfirming(false);
            onDelete();
          }}
        >
          Delete forever
        </TextButton>
      </div>
    </div>
  );
}

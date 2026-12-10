import { useState, type HTMLAttributes } from "react";
import { DialogueFrame } from "../dialogue-frame";
import { Goblin } from "../goblin";
import { IconButton } from "../icon-button";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { TextField } from "../text-field";
import { AccountLine } from "./account-line";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { CheckOption } from "./check-option";
import { CardPager } from "./card-pager";
import { FactList, type CardFact } from "./fact-list";

type CommandStatus = { text: string; tone: "working" | "waiting" | "danger" | "muted" };

const STATUS_CLASSES = { working: "text-working", waiting: "text-waiting", danger: "text-danger", muted: "text-muted" } as const;

type CommandCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  persona: string;
  asker: string;
  speaker: string;
  meta?: string;
  program: string;
  argv: readonly string[];
  place: string;
  folder: string;
  why: string;
  changes: string;
  notice: string;
  limit: string | null;
  status: CommandStatus | null;
  lines: readonly string[];
  note?: string;
  pager?: { position: number; total: number; onPositionChange: (position: number) => void };
  isBusy?: boolean;
  canSendOutput?: boolean;
  onRun?: (sendsOutput: boolean) => void;
  onDecline?: (note: string) => void;
  onDone?: () => void;
  onTerminal?: () => void;
};

export function CommandCard({ persona, asker, speaker, meta, program, argv, place, folder, why, changes, notice, limit, status, lines, note, pager, isBusy = false, canSendOutput = false, onRun, onDecline, onDone, onTerminal, "data-feature": feature }: CommandCardProps) {
  const [draft, setDraft] = useState("");
  const [sendsOutput, setSendsOutput] = useState(false);
  const facts: CardFact[] = [
    {
      icon: "folder",
      text: (
        <span className="grid min-w-0 gap-1">
          <bdi>{place}</bdi>
          <bdi className="font-mono text-xs wrap-anywhere">{folder}</bdi>
        </span>
      ),
    },
    { icon: "terminal", text: <bdi className="min-w-0 font-mono text-xs wrap-anywhere">{program}</bdi> },
  ];
  if (limit) facts.push({ icon: "clock", text: limit });
  return (
    <DialogueFrame data-feature={feature}>
      <CardHeader persona={persona} state={onRun ? "waiting" : "idle"} title={asker} meta={meta} />
      <ol aria-label="Command" className="flex flex-wrap gap-1 font-mono text-xs leading-relaxed">
        {argv.map((argument, index) => (
          <li key={index} className="max-w-full min-w-0">
            <bdi className="block rounded-control bg-sunk px-2 py-1 whitespace-pre-wrap wrap-anywhere">{argument}</bdi>
          </li>
        ))}
      </ol>
      <FactList facts={facts} />
      <p className="text-muted wrap-anywhere">
        <bdi>{notice}</bdi>
      </p>
      <div data-speaker={speaker}>
        <AccountLine
          lead={<Goblin persona={persona} state="idle" size="sm" />}
          name={<bdi>{speaker}</bdi>}
          detail={
            <span className="grid gap-1 wrap-anywhere">
              <bdi>{why}</bdi>
              <bdi>{changes}</bdi>
            </span>
          }
        />
      </div>
      {lines.length > 0 && (
        <ol aria-label="Last lines" aria-live="polite" className="grid rounded-control bg-sunk px-3 py-2 font-mono text-xs leading-relaxed">
          {lines.map((line, index) => (
            <li key={index} className="wrap-anywhere">
              <bdi>{line}</bdi>
            </li>
          ))}
        </ol>
      )}
      {status && (
        <p role="status" className={`${STATUS_CLASSES[status.tone]} wrap-anywhere`}>
          {status.text}
        </p>
      )}
      {note && (
        <p className="text-muted wrap-anywhere">
          <bdi>{note}</bdi>
        </p>
      )}
      {onRun && canSendOutput && <CheckOption label="Send output" isChecked={sendsOutput} onToggle={() => setSendsOutput((current) => !current)} />}
      {onDecline && <TextField icon="comment" label="Note" value={draft} onChange={setDraft} />}
      <CardFoot>
        {pager && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        {onTerminal && <IconButton icon="terminal" label="Open terminal" onClick={onTerminal} />}
        {onDecline && (
          <TextButton disabled={isBusy} onClick={() => onDecline(draft)}>
            Decline
          </TextButton>
        )}
        <span className="flex-1" />
        {onRun && (
          <Keycap icon="play" disabled={isBusy} onClick={() => onRun(sendsOutput)}>
            Run
          </Keycap>
        )}
        {onDone && (
          <Keycap icon="check" disabled={isBusy} onClick={onDone}>
            Done
          </Keycap>
        )}
      </CardFoot>
    </DialogueFrame>
  );
}

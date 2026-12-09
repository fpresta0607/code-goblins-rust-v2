import type { HTMLAttributes } from "react";
import type { IconName } from "../../Icon";
import { ClippedText } from "../clipped-text";
import type { CardChange } from "../decision-model-rules";
import { DialogueFrame } from "../dialogue-frame";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { CardPager } from "./card-pager";
import { ListedPhrase } from "../listed-phrase";
import { FactList } from "./fact-list";

const CHANGE_ICONS: Readonly<Record<CardChange["kind"], IconName>> = { model: "spark", keep: "spark", cap: "gauge", sent: "send", stopped: "close", none: "check" };

type ModelChangeCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  age: string;
  text: string;
  changes: readonly CardChange[];
  pager?: { position: number; total: number; onPositionChange: (position: number) => void };
  isBusy?: boolean;
  onDecline: () => void;
  onApply: () => void;
};

export function ModelChangeCard({ age, text, changes, pager, isBusy = false, onDecline, onApply, "data-feature": feature }: ModelChangeCardProps) {
  return (
    <DialogueFrame data-feature={feature}>
      <CardHeader persona="ceo" state="waiting" title="CEO" meta={age} />
      <FactList
        facts={changes.map((change) => ({
          icon: CHANGE_ICONS[change.kind],
          text: <ListedPhrase phrase={change.isOverCeiling ? [...change.phrase, ", over the ceiling"] : change.phrase} list={change.list} />,
          tone: change.kind === "sent" || change.isOverCeiling ? "waiting" : undefined,
        }))}
      />
      <ClippedText text={text} />
      <CardFoot>
        {pager && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        <TextButton disabled={isBusy} onClick={onDecline}>
          Decline
        </TextButton>
        <span className="flex-1" />
        <Keycap icon="check" disabled={isBusy} onClick={onApply}>
          Apply
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}

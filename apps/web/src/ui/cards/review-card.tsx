import type { ReactNode } from "react";
import { DialogueFrame } from "../dialogue-frame";
import { IconButton } from "../icon-button";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { Picture } from "../stream/picture";
import { CardFoot } from "./card-foot";
import { CardPager } from "./card-pager";
import { CardHeader } from "./card-header";
import { FactList, type CardFact } from "./fact-list";

type ReviewCardProps = {
  persona: string;
  asker: string;
  facts: readonly CardFact[];
  picture?: ReactNode;
  pictureCaption?: string;
  onOpenPicture?: () => void;
  pager?: { position: number; total: number; onPositionChange: (position: number) => void };
  isBusy?: boolean;
  onOpenChanges: () => void;
  onSendBack: () => void;
  onMerge: () => void;
};

export function ReviewCard({ persona, asker, facts, pager, isBusy, picture, pictureCaption, onOpenPicture, onOpenChanges, onSendBack, onMerge }: ReviewCardProps) {
  return (
    <DialogueFrame data-feature="review-card">
      <CardHeader persona={persona} title={asker} />
      <FactList facts={facts} />
      {picture && pictureCaption && onOpenPicture && <Picture caption={pictureCaption} onOpen={onOpenPicture}>{picture}</Picture>}
      <CardFoot>
        {pager && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        <IconButton icon="diff" label="Open changes" onClick={onOpenChanges} />
        <TextButton disabled={isBusy} onClick={onSendBack}>Send back</TextButton>
        <span className="flex-1" />
        <Keycap disabled={isBusy} icon="merge" onClick={onMerge}>
          Merge
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}

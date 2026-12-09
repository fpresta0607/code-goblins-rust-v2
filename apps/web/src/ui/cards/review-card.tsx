import type { ReactNode } from "react";
import { DialogueFrame } from "../dialogue-frame";
import { IconButton } from "../icon-button";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { Picture } from "../stream/picture";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { FactList, type CardFact } from "./fact-list";

type ReviewCardProps = {
  persona: string;
  asker: string;
  facts: readonly CardFact[];
  picture: ReactNode;
  pictureCaption: string;
  onOpenPicture: () => void;
  onOpenChanges: () => void;
  onSendBack: () => void;
  onMerge: () => void;
};

export function ReviewCard({ persona, asker, facts, picture, pictureCaption, onOpenPicture, onOpenChanges, onSendBack, onMerge }: ReviewCardProps) {
  return (
    <DialogueFrame>
      <CardHeader persona={persona} title={asker} />
      <FactList facts={facts} />
      <Picture caption={pictureCaption} onOpen={onOpenPicture}>
        {picture}
      </Picture>
      <CardFoot>
        <IconButton icon="diff" label="Open changes" onClick={onOpenChanges} />
        <TextButton onClick={onSendBack}>Send back</TextButton>
        <span className="flex-1" />
        <Keycap icon="merge" onClick={onMerge}>
          Merge
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}

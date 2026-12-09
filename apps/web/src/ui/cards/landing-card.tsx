import { DialogueFrame } from "../dialogue-frame";
import { RemoveButton } from "../remove-button";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { TrainReason } from "../train/train-reason";
import type { LandingCardView } from "../train/train-types";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { CardPager } from "./card-pager";
import { FactList, type CardFact } from "./fact-list";

type LandingCardProps = {
  view: LandingCardView;
  pager?: { position: number; total: number; onPositionChange: (position: number) => void };
  isRemoving: boolean;
  failure: string | null;
  onOpenQuest: () => void;
  onRemove: () => void;
};

export function LandingCard({ view, pager, isRemoving, failure, onOpenQuest, onRemove }: LandingCardProps) {
  const facts: CardFact[] = [{ icon: "merge", text: view.detail }];
  if (view.note) facts.push({ icon: "refresh", text: <span className="min-w-0 wrap-anywhere">Retrying: <bdi>{view.note}</bdi></span> });
  return (
    <DialogueFrame data-feature="landing-card" role="group" aria-label={`${view.need}: ${view.title}`}>
      <CardHeader persona={view.persona} state="waiting" title={view.title} meta={view.project} />
      <p className="font-semibold">{view.need}</p>
      {view.reason && <TrainReason reason={view.reason} />}
      <FactList facts={facts} />
      {view.outOfDate && <StateLine kind="error" text={view.outOfDate} />}
      {failure && (
        <div data-feature="merge-train-refused">
          <StateLine kind="error" text={failure} />
        </div>
      )}
      <CardFoot>
        {pager && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        <TextButton onClick={onOpenQuest}>Open quest</TextButton>
        <span className="flex-1" />
        {view.canRemove &&
          (isRemoving ? (
            <span role="status" className="text-muted">
              Removing
            </span>
          ) : (
            <RemoveButton label={`Remove ${view.title}`} onRemove={onRemove} />
          ))}
      </CardFoot>
    </DialogueFrame>
  );
}

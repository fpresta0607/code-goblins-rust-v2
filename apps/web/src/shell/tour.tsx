import { pagerText } from "../ui/card-pager";
import { CardFoot } from "../ui/cards/card-foot";
import { CardHeader } from "../ui/cards/card-header";
import { DialogueFrame } from "../ui/dialogue-frame";
import { IDEAS, TOUR } from "../ui/help/help-content";
import { IconButton } from "../ui/icon-button";
import { TextButton } from "../ui/text-button";
import { useShell } from "./shell-context";
import { IDEA_TARGETS } from "./tour-model";

const CARD_CLASSES = "w-setup max-w-full text-sm";

export function Tour() {
  const { tour, moveTour, openIdea, mode } = useShell();
  if (tour.kind === "offered") {
    return (
      <DialogueFrame role="group" aria-label="Tour" data-feature="tour-offer" className={CARD_CLASSES}>
        <CardHeader persona="ceo" title={TOUR.title} />
        <p>{TOUR.text}</p>
        <CardFoot>
          <TextButton onClick={() => moveTour("leave")}>{TOUR.decline}</TextButton>
          <span className="flex-1" />
          <TextButton onClick={() => moveTour("start")}>{TOUR.start}</TextButton>
        </CardFoot>
      </DialogueFrame>
    );
  }
  if (tour.kind !== "card") return null;
  const index = IDEAS.findIndex((idea) => idea.id === tour.idea);
  const idea = IDEAS[index];
  const isLast = index === IDEAS.length - 1;
  const target = IDEA_TARGETS[idea.id];
  return (
    <DialogueFrame role="group" aria-label="Tour" data-feature={`tour-${idea.id}`} className={CARD_CLASSES}>
      <CardHeader persona="ceo" title={idea.name} meta={pagerText(index, IDEAS.length)} />
      <p>{idea.text}</p>
      <CardFoot>
        <TextButton onClick={() => moveTour("leave")}>{TOUR.leave}</TextButton>
        <span className="flex-1" />
        <TextButton disabled={target.kind === "mode" && target.mode === mode} onClick={() => openIdea(idea.id)}>
          {idea.press}
        </TextButton>
        <IconButton isStrong icon={isLast ? "check" : "next"} label={isLast ? TOUR.done : TOUR.next} onClick={() => moveTour("next")} />
      </CardFoot>
    </DialogueFrame>
  );
}

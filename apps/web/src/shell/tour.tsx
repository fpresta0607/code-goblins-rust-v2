import { useEffect, useRef, type MouseEvent } from "react";
import { Icon } from "../Icon";
import { pagerText } from "../ui/card-pager";
import { CardFoot } from "../ui/cards/card-foot";
import { CardHeader } from "../ui/cards/card-header";
import { DialogueFrame } from "../ui/dialogue-frame";
import { IDEAS, TOUR, type IdeaId } from "../ui/help/help-content";
import { TextButton } from "../ui/text-button";
import { useShell } from "./shell-context";
import { IDEA_TARGETS, isTourShown } from "./tour-model";

const CARD_CLASSES = "w-setup max-w-full text-sm";

function firstClickOnly(action: () => void) {
  return (event: MouseEvent<HTMLButtonElement>) => {
    if (event.detail <= 1) action();
  };
}

export function Tour({ onClose }: { onClose: () => void }) {
  const { tour, moveTour, openIdea, away } = useShell();
  const frameRef = useRef<HTMLDivElement>(null);
  const wayOnRef = useRef<HTMLButtonElement>(null);
  const shown = tour.kind === "card" ? tour.idea : tour.kind;
  useEffect(() => {
    frameRef.current?.scrollIntoView({ block: "nearest" });
  }, [shown]);

  if (!isTourShown(tour)) return null;
  const idea = tour.kind === "card" ? IDEAS.find((candidate) => candidate.id === tour.idea) : undefined;
  const index = idea ? IDEAS.indexOf(idea) : -1;
  const isLast = index === IDEAS.length - 1;
  const target = idea ? IDEA_TARGETS[idea.id] : undefined;
  const isPressDone = target?.kind === "away" && away.mode === "away";
  const canPress = target?.kind !== "away" || away.mode === "ask";

  const leave = () => {
    moveTour("leave");
    onClose();
  };
  const goOn = () => {
    moveTour(idea ? "next" : "start");
    if (isLast) onClose();
    else wayOnRef.current?.focus();
  };
  const press = (id: IdeaId) => {
    openIdea(id);
    if (IDEA_TARGETS[id].kind === "away") wayOnRef.current?.focus();
  };

  return (
    <DialogueFrame
      ref={frameRef}
      role="group"
      aria-label="Tour"
      data-feature={`tour-${idea ? idea.id : "offer"}`}
      className={CARD_CLASSES}
      onKeyDown={(event) => {
        if (event.key === "Escape") leave();
      }}
    >
      <CardHeader persona="ceo" title={idea ? idea.name : TOUR.title} meta={idea ? pagerText(index, IDEAS.length) : undefined} />
      <p>{idea ? idea.text : TOUR.text}</p>
      <CardFoot>
        <TextButton onClick={firstClickOnly(leave)}>{idea ? TOUR.leave : TOUR.decline}</TextButton>
        {idea &&
          (isPressDone ? (
            <span role="status" className="flex h-control-md items-center gap-2 px-3 text-muted">
              <Icon name="moon" />
              {TOUR.awayOn}
            </span>
          ) : (
            <TextButton disabled={!canPress} onClick={firstClickOnly(() => press(idea.id))}>
              {idea.press}
            </TextButton>
          ))}
        <span className="flex-1" />
        <TextButton ref={wayOnRef} onClick={firstClickOnly(goOn)}>
          {idea ? (isLast ? TOUR.done : TOUR.next) : TOUR.start}
        </TextButton>
      </CardFoot>
    </DialogueFrame>
  );
}

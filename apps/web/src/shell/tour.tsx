import { useLayoutEffect, useRef, type MouseEvent } from "react";
import { Icon } from "../Icon";
import { pagerText } from "../ui/card-pager";
import { CardFoot } from "../ui/cards/card-foot";
import { CardHeader } from "../ui/cards/card-header";
import type { ComposerMode } from "../ui/composer-mode";
import { IDEAS, TOUR, type IdeaId } from "../ui/help/help-content";
import { PanelDialog } from "../ui/panel-dialog";
import { TextButton } from "../ui/text-button";
import { readToken } from "./read-token";
import type { TourEvent } from "./tour-model";

type TourProps = {
  idea: IdeaId;
  mode: ComposerMode;
  onMove: (event: TourEvent) => void;
  onPress: (idea: IdeaId) => void;
};

const TARGETS: Record<IdeaId, readonly string[]> = {
  ceo: ['[data-feature="composer"] [data-mode]'],
  quest: ["[data-tour-quest]", '[data-feature="sidebar-new-quest"]', "[data-tour-launcher]"],
  goblin: ['[data-feature="sidebar-goblin"]', '[data-feature="crew-faces"] button', '[data-feature="sidebar-search"]', "[data-tour-launcher]"],
  "command-center": ['[data-feature="sidebar-command-center"]', 'header [data-feature="command-center-button"]'],
  away: ['[data-feature="sidebar-away"]', '[data-feature="composer"] button[title="Shift Tab"]'],
};

function firstClickOnly(action: () => void) {
  return (event: MouseEvent<HTMLButtonElement>) => {
    if (event.detail <= 1) action();
  };
}

export function Tour({ idea, mode, onMove, onPress }: TourProps) {
  const spotRef = useRef<HTMLDivElement>(null);
  const cardRef = useRef<HTMLDivElement>(null);
  const nextRef = useRef<HTMLButtonElement>(null);
  const index = IDEAS.findIndex((item) => item.id === idea);
  const current = IDEAS[index];
  const isLast = index === IDEAS.length - 1;

  useLayoutEffect(() => {
    const spot = spotRef.current;
    const card = cardRef.current;
    const root = card?.closest("[data-tour-root], .ui");
    if (!spot || !card || !root) return;
    const gap = parseFloat(readToken("--space-4"));
    const place = () => {
      const target = TARGETS[idea].map((selector) => root.querySelector<HTMLElement>(selector)).find((element) => element?.offsetWidth);
      if (!target) return;
      target.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "instant" });
      const { left, right, top, bottom, width, height } = target.getBoundingClientRect();
      Object.assign(spot.style, { left: left + "px", top: top + "px", width: width + "px", height: height + "px" });
      const beside = right + card.offsetWidth + gap * 2 <= innerWidth;
      const above = top > innerHeight - bottom;
      const available = beside ? innerHeight : above ? top : innerHeight - bottom;
      card.style.maxHeight = available - gap * 2 + "px";
      const x = beside ? right + gap : left + (width - card.offsetWidth) / 2;
      const y = beside ? top + (height - card.offsetHeight) / 2 : above ? top - card.offsetHeight - gap : bottom + gap;
      card.style.left = Math.max(gap, Math.min(x, innerWidth - card.offsetWidth - gap)) + "px";
      card.style.top = Math.max(gap, Math.min(y, innerHeight - card.offsetHeight - gap)) + "px";
    };
    place();
    const observer = new ResizeObserver(place);
    observer.observe(root);
    observer.observe(card);
    for (const selector of TARGETS[idea]) {
      const target = root.querySelector(selector);
      if (target) observer.observe(target);
    }
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  });

  useLayoutEffect(() => {
    nextRef.current?.focus({ preventScroll: true });
  }, [idea]);

  return (
    <PanelDialog label="Tour" isFullScreen isSpotlight onClose={() => onMove("leave")}>
      <div ref={spotRef} aria-hidden="true" data-spotlight="" className="absolute rounded-control" />
      <div ref={cardRef} data-tour-card="" data-feature={`tour-${idea}`} className="absolute grid gap-3 overflow-auto rounded-surface bg-surface p-4 text-sm">
        <div aria-live="polite" className="grid gap-2">
          <CardHeader persona="ceo" title={current.name} meta={pagerText(index, IDEAS.length)} />
          <p>{current.text}</p>
        </div>
        <div className="flex justify-start text-working">
          {idea === "away" && mode === "away" ? (
            <span role="status" className="flex h-control-md items-center gap-2 px-3">
              <Icon name="moon" />
              {TOUR.awayOn}
            </span>
          ) : (
            <TextButton disabled={idea === "away" && mode !== "ask"} onClick={firstClickOnly(() => onPress(idea))}>
              {current.press}
            </TextButton>
          )}
        </div>
        <CardFoot>
          <TextButton onClick={firstClickOnly(() => onMove("leave"))}>{TOUR.leave}</TextButton>
          <span className="flex-1" />
          <TextButton disabled={index === 0} onClick={firstClickOnly(() => onMove("back"))}>{TOUR.back}</TextButton>
          <TextButton ref={nextRef} onClick={firstClickOnly(() => onMove("next"))}>{isLast ? TOUR.done : TOUR.next}</TextButton>
        </CardFoot>
      </div>
    </PanelDialog>
  );
}

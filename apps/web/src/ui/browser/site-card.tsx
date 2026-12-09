import type { Ref } from "react";
import { SITE_PICTURE } from "../../browser-sites";
import { Icon } from "../../Icon";
import { joinWords } from "../figure-format";
import { Goblin } from "../goblin";
import { joinClasses } from "../join-classes";
import type { SiteCardView } from "./browser-types";

type SiteCardProps = {
  card: SiteCardView;
  pictureUrl: string | null;
  ref?: Ref<HTMLButtonElement>;
  onOpen: () => void;
};

export function SiteCard({ card, pictureUrl, ref, onOpen }: SiteCardProps) {
  return (
    <button
      ref={ref}
      type="button"
      aria-label={card.label}
      onClick={onOpen}
      className="grid w-full min-w-0 content-start justify-normal gap-2 rounded-surface p-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none"
    >
      <span
        data-picture
        className="block w-full overflow-hidden rounded-control bg-sunk p-2 ring-1 ring-divider"
        style={{ aspectRatio: `${SITE_PICTURE.width} / ${SITE_PICTURE.height}` }}
      >
        {pictureUrl ? (
          <img
            src={pictureUrl}
            alt=""
            width={SITE_PICTURE.width}
            height={SITE_PICTURE.height}
            draggable={false}
            className={joinClasses("block size-full rounded-control object-contain", !card.isAnswering && "opacity-50")}
          />
        ) : (
          <span className="grid size-full place-items-center text-muted">
            <Icon name="globe" />
          </span>
        )}
      </span>
      <span className="grid min-w-0 gap-1">
        <span className="leading-snug font-semibold wrap-anywhere">{card.name}</span>
        <span className="text-xs text-muted wrap-anywhere">{card.project}</span>
        {card.goblins.length > 0 && (
          <span className="flex min-w-0 items-center gap-2 text-xs text-muted">
            <span className="flex flex-none items-center gap-1">
              {card.goblins.map((goblin, index) => (
                <Goblin key={`${index}-${goblin.name}`} persona={goblin.persona} state={goblin.state} size="sm" />
              ))}
            </span>
            <span className="min-w-0 wrap-anywhere">{joinWords(card.goblins.map((goblin) => goblin.name))}</span>
          </span>
        )}
        {card.when && (
          <span className={joinClasses("flex items-center gap-1 text-xs", card.isAnswering ? "text-muted" : "text-waiting")}>
            {!card.isAnswering && <Icon name="alert" className="flex-none" />}
            {card.when}
          </span>
        )}
      </span>
    </button>
  );
}

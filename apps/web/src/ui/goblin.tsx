import { useLayoutEffect, useRef, useState } from "react";
import { DONE_LOOP_MS, animationKey, playsLoop, portraitKey, portraitPlacement, type GoblinState } from "./goblin-art";
import { joinClasses } from "./join-classes";

const PORTRAITS = import.meta.glob<string>("../assets/roster/portraits/*.png", { eager: true, query: "?url", import: "default" });
const ANIMATIONS = import.meta.glob<string>("../assets/roster/animations/*/*.webp", { eager: true, query: "?url", import: "default" });

export type GoblinSize = "sm" | "md" | "lg" | "hero";

const SIZE_CLASSES: Record<GoblinSize, string> = {
  sm: "size-portrait-sm",
  md: "size-portrait-md",
  lg: "size-portrait-lg",
  hero: "size-portrait-hero",
};

type GoblinProps = {
  persona: string;
  state: GoblinState;
  size: GoblinSize;
  label?: string;
  isLive?: boolean;
  isChosen?: boolean;
  className?: string;
};

export function Goblin({ persona, state, size, label = "", isLive = false, isChosen = false, className }: GoblinProps) {
  const portrait = PORTRAITS[portraitKey(persona)];
  const [hasFinished, setHasFinished] = useState(false);
  const playback = useRef<Animation | null>(null);
  const shouldPlay = playsLoop(state, isLive) && !hasFinished;

  useLayoutEffect(() => {
    setHasFinished(false);
    return () => playback.current?.cancel();
  }, [portrait, state]);

  const playOnce = (image: HTMLImageElement) => {
    playback.current?.cancel();
    if (image.currentSrc !== image.src) {
      setHasFinished(true);
      return;
    }
    const loop = image.animate([{ opacity: 1 }, { opacity: 0 }], { duration: DONE_LOOP_MS, easing: "step-end" });
    loop.onfinish = () => setHasFinished(true);
    playback.current = loop;
  };

  return (
    <span
      className={joinClasses("relative block flex-none overflow-hidden rounded-full bg-tint", SIZE_CLASSES[size], isChosen && "outline-2 outline-offset-2 outline-focus", className)}
    >
      <picture className="contents">
        {/* The picture has no box of its own, so its source must not become a flex or grid item beside the image. */}
        {shouldPlay && <source media="(prefers-reduced-motion: reduce)" srcSet={portrait} className="hidden" />}
        <img
          onLoad={state === "done" && shouldPlay ? (event) => playOnce(event.currentTarget) : undefined}
          src={shouldPlay ? ANIMATIONS[animationKey(persona, state)] : portrait}
          alt={label}
          draggable={false}
          style={portraitPlacement(persona)}
          className="absolute block h-auto max-w-none"
        />
      </picture>
    </span>
  );
}

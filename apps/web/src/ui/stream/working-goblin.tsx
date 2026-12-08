import { useEffect, useMemo, useRef, useSyncExternalStore } from "react";
import { GOBLIN_LOOPS, SPRITE_SIZE, SPRITE_TICK_MS, SPRITE_TONES, frameStarts, loopTicks, stripPaths, type GoblinActivity, type SpriteLoop, type SpriteTone } from "../sprite-layout";

const REDUCED_MOTION = "(prefers-reduced-motion: reduce)";

const TONE_CLASSES: Record<SpriteTone, string> = {
  skin: "fill-sprite-skin",
  shade: "fill-sprite-shade",
  ink: "fill-sprite-ink",
  glow: "fill-sprite-glow",
};

function subscribeToMotion(onChange: () => void) {
  const query = window.matchMedia(REDUCED_MOTION);
  query.addEventListener("change", onChange);
  return () => query.removeEventListener("change", onChange);
}

function prefersReducedMotion() {
  return window.matchMedia(REDUCED_MOTION).matches;
}

/** The strip jumps a whole frame to the left at each frame's start and holds there until the next. */
function stripKeyframes(loop: SpriteLoop): Keyframe[] {
  const frameAt = (index: number) => `translateX(calc(${-index} * var(--sprite-frame)))`;
  const keyframes = frameStarts(loop).map((offset, index): Keyframe => ({ transform: frameAt(index), offset, easing: "step-end" }));
  return [...keyframes, { transform: frameAt(loop.steps.length - 1), offset: 1 }];
}

type WorkingGoblinProps = {
  /** What the goblin acts out. Use goblinActivity to derive it from what the runtime reports. */
  activity?: GoblinActivity;
  isLarge?: boolean;
  isStill?: boolean;
  label?: string;
};

export function WorkingGoblin({ activity = "thinking", isLarge = false, isStill = false, label }: WorkingGoblinProps) {
  const stripRef = useRef<SVGSVGElement>(null);
  const isReduced = useSyncExternalStore(subscribeToMotion, prefersReducedMotion);
  const loop = GOBLIN_LOOPS[activity];
  const isPlaying = !isStill && !isReduced;
  // Standing still needs one frame only, so nothing is left to move.
  const frames = useMemo(() => (isPlaying ? loop.steps.map((step) => step.frame) : [loop.steps[loop.still].frame]), [loop, isPlaying]);
  const paths = useMemo(() => stripPaths(frames), [frames]);

  useEffect(() => {
    if (!isPlaying) return;
    const animation = stripRef.current?.animate(stripKeyframes(loop), {
      duration: loopTicks(loop) * SPRITE_TICK_MS,
      iterations: loop.isOnce ? 1 : Infinity,
      fill: "forwards",
    });
    return () => animation?.cancel();
  }, [loop, isPlaying]);

  return (
    <span
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      data-activity={activity}
      data-large={isLarge ? "" : undefined}
      className="sprite"
    >
      <svg ref={stripRef} viewBox={`0 0 ${frames.length * SPRITE_SIZE} ${SPRITE_SIZE}`} width={frames.length * SPRITE_SIZE} height={SPRITE_SIZE} className="sprite-strip">
        {SPRITE_TONES.map((tone) => (
          <path key={tone} d={paths[tone]} className={TONE_CLASSES[tone]} />
        ))}
      </svg>
    </span>
  );
}

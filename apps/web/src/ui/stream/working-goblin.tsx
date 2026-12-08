import { useEffect, useRef } from "react";
import { DITHER_STEP_MS, spriteCells, type SpriteCell } from "../sprite-layout";

const CELLS = spriteCells();

const DITHER_KEYFRAMES: Keyframe[] = [
  { opacity: 1, offset: 0 },
  { opacity: 1, offset: 0.49 },
  { opacity: 0.5, offset: 0.5 },
  { opacity: 0.5, offset: 1 },
];

const EYE_KEYFRAMES: Keyframe[] = [
  { transform: "none", opacity: 1, offset: 0, easing: "steps(1)" },
  { transform: "translateX(calc(-1 * var(--px)))", opacity: 1, offset: 0.3, easing: "steps(1)" },
  { transform: "none", opacity: 1, offset: 0.44, easing: "steps(1)" },
  { transform: "translateX(var(--px))", opacity: 1, offset: 0.6, easing: "steps(1)" },
  { transform: "none", opacity: 1, offset: 0.74, easing: "steps(1)" },
  { transform: "none", opacity: 0, offset: 0.9, easing: "steps(1)" },
  { transform: "none", opacity: 1, offset: 0.94, easing: "steps(1)" },
  { transform: "none", opacity: 1, offset: 1 },
];

function cellClass(cell: SpriteCell): string {
  if (cell.kind === "skin") return "bg-sprite-skin";
  return cell.kind === "visor" ? "bg-sprite-visor" : "";
}

type WorkingGoblinProps = {
  isLarge?: boolean;
  isStill?: boolean;
  label?: string;
};

export function WorkingGoblin({ isLarge = false, isStill = false, label }: WorkingGoblinProps) {
  const faceRef = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    const face = faceRef.current;
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
    if (!face || isStill) return;
    let animations: Animation[] = [];
    const stop = () => {
      for (const animation of animations) animation.cancel();
      animations = [];
    };
    const start = () => {
      stop();
      if (motion.matches) return;
      for (const skin of face.querySelectorAll<HTMLElement>("[data-delay]")) {
        const delay = Number(skin.dataset.delay) * DITHER_STEP_MS;
        animations.push(skin.animate(DITHER_KEYFRAMES, { duration: 1100, iterations: Infinity, delay: -delay, easing: "linear" }));
      }
      const eyes = face.querySelector<HTMLElement>("[data-eyes]");
      if (eyes) animations.push(eyes.animate(EYE_KEYFRAMES, { duration: 4400, iterations: Infinity }));
    };
    start();
    motion.addEventListener("change", start);
    return () => {
      motion.removeEventListener("change", start);
      stop();
    };
  }, [isStill]);

  return (
    <span
      ref={faceRef}
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      data-large={isLarge ? "" : undefined}
      className="sprite"
    >
      {CELLS.map((cell, index) => (
        <i key={index} data-delay={cell.kind === "skin" ? cell.delay : undefined} className={cellClass(cell)} />
      ))}
      <span data-eyes="" className="sprite-eyes">
        <i className="bg-sprite-eye" />
        <i />
        <i className="bg-sprite-eye" />
      </span>
    </span>
  );
}

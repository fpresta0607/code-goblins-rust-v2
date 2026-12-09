import { useLayoutEffect, useRef, useState } from "react";
import type { StageDirection } from "./stage-graph";

export function useStageDirection(rankCount: number) {
  const ref = useRef<HTMLDivElement>(null);
  const [direction, setDirection] = useState<StageDirection>("down");

  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    const measure = () => {
      const style = getComputedStyle(element);
      const column = parseFloat(style.getPropertyValue("--stage-column"));
      const gap = parseFloat(style.getPropertyValue("--stage-gap"));
      const acrossWidth = rankCount * column + Math.max(0, rankCount - 1) * gap;
      const roomWidth = element.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
      setDirection(roomWidth >= acrossWidth ? "across" : "down");
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [rankCount]);

  return { ref, direction };
}

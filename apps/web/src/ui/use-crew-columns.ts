import { useLayoutEffect, useRef, useState } from "react";
import { crewColumns, PHONE_COLUMNS } from "./crew-grid-layout";

export function useCrewColumns(isPhone: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  const [columns, setColumns] = useState(PHONE_COLUMNS);

  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    const measure = () => {
      const style = getComputedStyle(element);
      setColumns(crewColumns(element.clientWidth, parseFloat(style.getPropertyValue("--crew-square")), parseFloat(style.columnGap), isPhone));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [isPhone]);

  return { ref, columns };
}

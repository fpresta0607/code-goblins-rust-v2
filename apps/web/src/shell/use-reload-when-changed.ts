import { useEffect, useRef } from "react";

export function useReloadWhenChanged(watched: string, reload: () => void) {
  const seen = useRef(watched);
  useEffect(() => {
    if (seen.current === watched) return;
    seen.current = watched;
    reload();
  }, [watched, reload]);
}

import { useCallback, useEffect, useRef, useState } from "react";

export type Polled<T> = {
  value: T | null;
  error: string;
  isLoading: boolean;
  refresh: () => void;
};

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Reads on an interval and keeps the last good value while a read fails, so
 * a refresh never blanks the view. Unmounting cancels the read, never the work. */
export function usePolled<T>(load: (signal: AbortSignal) => Promise<T>, intervalMs: number): Polled<T> {
  const loader = useRef(load);
  loader.current = load;
  const [state, setState] = useState<{ value: T | null; error: string; isLoading: boolean }>({ value: null, error: "", isLoading: true });
  const [revision, setRevision] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = async () => {
      try {
        const value = await loader.current(controller.signal);
        if (!controller.signal.aborted) setState({ value, error: "", isLoading: false });
      } catch (error) {
        if (!controller.signal.aborted) setState((previous) => ({ value: previous.value, error: errorMessage(error), isLoading: false }));
      } finally {
        if (!controller.signal.aborted) timer = setTimeout(() => void poll(), intervalMs);
      }
    };
    void poll();
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [intervalMs, revision]);

  const refresh = useCallback(() => setRevision((value) => value + 1), []);
  return { ...state, refresh };
}

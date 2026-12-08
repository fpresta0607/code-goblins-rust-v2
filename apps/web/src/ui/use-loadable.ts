import { useCallback, useEffect, useRef, useState } from "react";
import { loadableFromError, ready, type Loadable } from "./loadable";

type Loader<Data> = (signal: AbortSignal) => Promise<Data>;

/** Loads one piece of data, again whenever its key changes or reload is called.
    A null loader waits. A reload keeps what is shown until the new data arrives. */
export function useLoadable<Data>(load: Loader<Data> | null, key: string): { state: Loadable<Data>; reload: () => void; replace: (data: Data) => void } {
  const [state, setState] = useState<Loadable<Data>>({ status: "loading" });
  const [version, setVersion] = useState(0);
  const loadRef = useRef(load);
  const shownKey = useRef<string | null>(null);
  const isWaiting = load === null;

  useEffect(() => {
    loadRef.current = load;
  });

  useEffect(() => {
    const current = loadRef.current;
    if (!current) return;
    if (shownKey.current !== key) setState({ status: "loading" });
    shownKey.current = key;
    const controller = new AbortController();
    current(controller.signal).then(
      (data) => {
        if (!controller.signal.aborted) setState(ready(data));
      },
      (error: unknown) => {
        if (!controller.signal.aborted) setState(loadableFromError(error));
      },
    );
    return () => controller.abort();
  }, [key, version, isWaiting]);

  const reload = useCallback(() => setVersion((current) => current + 1), []);
  const replace = useCallback((data: Data) => setState(ready(data)), []);
  return { state, reload, replace };
}

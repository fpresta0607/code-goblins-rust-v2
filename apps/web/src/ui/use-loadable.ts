import { useCallback, useEffect, useRef, useState } from "react";
import { loadableFor, loadableFromError, ready, type KeyedLoadable, type Loadable } from "./loadable";

type Loader<Data> = (signal: AbortSignal) => Promise<Data>;

/** Loads one piece of data, again whenever its key changes or reload is called.
    A null loader waits. A reload keeps what is shown until the new data arrives. */
export function useLoadable<Data>(load: Loader<Data> | null, key: string): { state: Loadable<Data>; reload: () => void; replace: (data: Data) => void } {
  const [loaded, setLoaded] = useState<KeyedLoadable<Data>>({ key, state: { status: "loading" } });
  const [version, setVersion] = useState(0);
  const loadRef = useRef(load);
  const keyRef = useRef(key);
  const isWaiting = load === null;

  useEffect(() => {
    loadRef.current = load;
    keyRef.current = key;
  });

  useEffect(() => {
    const current = loadRef.current;
    if (!current) return;
    const controller = new AbortController();
    current(controller.signal).then(
      (data) => {
        if (!controller.signal.aborted) setLoaded({ key, state: ready(data) });
      },
      (error: unknown) => {
        if (!controller.signal.aborted) setLoaded({ key, state: loadableFromError(error) });
      },
    );
    return () => controller.abort();
  }, [key, version, isWaiting]);

  const reload = useCallback(() => setVersion((current) => current + 1), []);
  const replace = useCallback((data: Data) => setLoaded({ key: keyRef.current, state: ready(data) }), []);
  return { state: loadableFor(loaded, key), reload, replace };
}

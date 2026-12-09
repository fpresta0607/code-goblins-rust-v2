import { loadableFromError, ready, type Loadable } from "../ui/loadable";
import { usePolled } from "../use-polled";

export function useServedPoll<Data>(load: (signal: AbortSignal) => Promise<Data>, intervalMs: number): { state: Loadable<Data>; staleError: string; refresh: () => void } {
  const polled = usePolled(async (signal): Promise<Loadable<Data>> => {
    try {
      return ready(await load(signal));
    } catch (error) {
      const unserved = loadableFromError(error);
      if (unserved.status === "unavailable") return unserved;
      throw error;
    }
  }, intervalMs);
  const state: Loadable<Data> = polled.value ?? (polled.error ? { status: "error", message: polled.error } : { status: "loading" });
  return { state, staleError: polled.value ? polled.error : "", refresh: polled.refresh };
}

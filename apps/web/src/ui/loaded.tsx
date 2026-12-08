import type { ReactNode } from "react";
import { LoadLine } from "./load-line";
import type { Loadable } from "./loadable";

type LoadedProps<Data> = {
  state: Loadable<Data>;
  /** The line shown while the engine does not serve this data. */
  unavailable: string;
  onRetry?: () => void;
  children: (data: Data) => ReactNode;
};

/** Draws data once it is ready, and one honest line until then. */
export function Loaded<Data>({ state, unavailable, onRetry, children }: LoadedProps<Data>) {
  if (state.status === "ready") return <>{children(state.data)}</>;
  return <LoadLine state={state} unavailable={unavailable} onRetry={onRetry} />;
}

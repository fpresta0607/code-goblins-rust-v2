import type { ReactNode } from "react";
import type { Loadable } from "./loadable";
import { StateLine } from "./state-line";

type LoadedProps<Data> = {
  state: Loadable<Data>;
  /** The line shown while the engine does not serve this data. */
  unavailable: string;
  onRetry?: () => void;
  children: (data: Data) => ReactNode;
};

/** Draws data once it is ready, and one honest line until then. */
export function Loaded<Data>({ state, unavailable, onRetry, children }: LoadedProps<Data>) {
  switch (state.status) {
    case "loading":
      return <StateLine kind="loading" />;
    case "unavailable":
      return <StateLine kind="note" text={unavailable} />;
    case "error":
      return <StateLine kind="error" text={state.message} onRetry={onRetry} />;
    case "ready":
      return <>{children(state.data)}</>;
  }
}

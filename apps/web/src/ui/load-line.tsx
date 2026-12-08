import type { Loadable } from "./loadable";
import { StateLine } from "./state-line";

export type Pending = Exclude<Loadable<never>, { status: "ready" }>;

type LoadLineProps = {
  state: Pending;
  /** The line shown while the engine does not serve this data. */
  unavailable: string;
  onRetry?: () => void;
};

/** The one honest line for data that is not there: loading, not served yet, or failed. */
export function LoadLine({ state, unavailable, onRetry }: LoadLineProps) {
  switch (state.status) {
    case "loading":
      return <StateLine kind="loading" />;
    case "unavailable":
      return <StateLine kind="note" text={unavailable} />;
    case "error":
      return <StateLine kind="error" text={state.message} onRetry={onRetry} />;
  }
}

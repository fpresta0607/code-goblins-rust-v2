import { ApiError } from "../client.ts";

/** One piece of data on its way to a screen. "unavailable" means the engine does not serve it yet. */
export type Loadable<Data> = { status: "loading" } | { status: "ready"; data: Data } | { status: "unavailable" } | { status: "error"; message: string };

/** What the engine answers for a route it does not have: 404 to a read, 405 to a write. */
const UNSERVED_STATUSES: readonly number[] = [404, 405, 501];

export function ready<Data>(data: Data): Loadable<Data> {
  return { status: "ready", data };
}

export function failureMessage(error: unknown): string {
  return error instanceof Error && error.message ? error.message : "The request failed.";
}

/** A missing endpoint is the honest empty state; anything else is an error the owner can retry. */
export function loadableFromError(error: unknown): { status: "unavailable" } | { status: "error"; message: string } {
  if (error instanceof ApiError && UNSERVED_STATUSES.includes(error.status)) return { status: "unavailable" };
  return { status: "error", message: failureMessage(error) };
}

export function failureWithStatus(error: unknown): string {
  const message = failureMessage(error);
  if (!(error instanceof ApiError) || message.includes(`(${error.status})`)) return message;
  return `${message} (${error.status})`;
}

export type KeyedLoadable<Data> = { key: string; state: Loadable<Data> };

export function loadableFor<Data>(loaded: KeyedLoadable<Data>, key: string): Loadable<Data> {
  return loaded.key === key ? loaded.state : { status: "loading" };
}

export function mapLoadable<Data, Mapped>(state: Loadable<Data>, map: (data: Data) => Mapped): Loadable<Mapped> {
  return state.status === "ready" ? ready(map(state.data)) : state;
}

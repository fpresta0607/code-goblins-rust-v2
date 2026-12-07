/** Stores correlation IDs and hashes, never credentials or request bodies. The server owns outcomes. */
import { ApiError } from "./client.ts";
export type DeliveryKind = "commit" | "ship" | "merge";
export interface DeliveryEntry {
  id: string;
  payload_sha256: string;
  complete: boolean;
}
type Journal = Partial<Record<DeliveryKind, DeliveryEntry>>;
const key = (project: string) => `goblins.delivery.v1.${project}`;
export function readDelivery(project: string): Journal {
  try {
    const value = JSON.parse(localStorage.getItem(key(project)) || "{}");
    const entries: Journal = {};
    for (const kind of ["commit", "ship", "merge"] as const) {
      const row = value[kind];
      if (
        row &&
        typeof row.id === "string" &&
        /^[A-Za-z0-9-]{1,100}$/.test(row.id) &&
        typeof row.payload_sha256 === "string" &&
        /^[a-f0-9]{64}$/.test(row.payload_sha256) &&
        typeof row.complete === "boolean"
      )
        entries[kind] = row;
    }
    return entries;
  } catch {
    return {};
  }
}
export async function deliveryOperation(
  project: string,
  kind: DeliveryKind,
  payload: unknown,
): Promise<string> {
  const bytes = new TextEncoder().encode(JSON.stringify(payload));
  const digest = Array.from(
    new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)),
    (value) => value.toString(16).padStart(2, "0"),
  ).join("");
  const journal = readDelivery(project);
  const current = journal[kind];
  if (current?.payload_sha256 === digest) return current.id;
  if (current && !current.complete)
    throw new Error(
      `Inspect the existing ${kind} operation before starting a different request. Its outcome has not been confirmed.`,
    );
  const id = `${kind}-${crypto.randomUUID()}`;
  journal[kind] = { id, payload_sha256: digest, complete: false };
  // A failed write stops publication so its correlation ID cannot be silently lost.
  localStorage.setItem(key(project), JSON.stringify(journal));
  return id;
}
export function completeDelivery(
  project: string,
  kind: DeliveryKind,
  id: string,
) {
  const journal = readDelivery(project);
  if (journal[kind]?.id === id) {
    journal[kind]!.complete = true;
    localStorage.setItem(key(project), JSON.stringify(journal));
  }
}

/** A completed HTTP rejection plus an authoritative missing ledger entry allows an edited retry. */
export async function releaseRejectedDelivery(
  project: string,
  kind: DeliveryKind,
  error: unknown,
  status: (id: string) => Promise<unknown>,
) {
  const current = readDelivery(project)[kind];
  if (!current || !(error instanceof ApiError)) return;
  try {
    await status(current.id);
  } catch (lookup) {
    if (lookup instanceof ApiError && lookup.status === 404)
      completeDelivery(project, kind, current.id);
  }
}

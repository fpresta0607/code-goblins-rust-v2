import type { ReleaseNote } from "../ui/help/help-content.ts";
import type { PreferenceStorage } from "./preferences.ts";

export const SEEN_VERSION_KEY = "goblins-whats-new-seen";

export function releaseNote(version: string, notes: readonly ReleaseNote[]): ReleaseNote | null {
  return notes.find((note) => note.version === version) ?? null;
}

export function isUpdate(seenVersion: string | null, runningVersion: string): boolean {
  return seenVersion !== null && seenVersion !== runningVersion;
}

export function readSeenVersion(storage: Pick<PreferenceStorage, "getItem">): string | null {
  return storage.getItem(SEEN_VERSION_KEY);
}

export function persistSeenVersion(version: string, storage: Pick<PreferenceStorage, "setItem">): void {
  storage.setItem(SEEN_VERSION_KEY, version);
}

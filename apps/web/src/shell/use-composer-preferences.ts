import { useSyncExternalStore } from "react";
import { changeComposerPreferences, readComposerPreferences, subscribeComposerPreferences, type ComposerPreferences } from "../composer-preferences";
import { PREFERENCES } from "./preferences";

let cached: { key: string; value: ComposerPreferences } | null = null;

function current(): ComposerPreferences {
  const value = readComposerPreferences(PREFERENCES);
  const key = `${value.sendKey} ${value.followUp}`;
  if (cached?.key !== key) cached = { key, value };
  return cached.value;
}

function subscribe(listener: () => void): () => void {
  const stop = subscribeComposerPreferences(listener);
  window.addEventListener("storage", listener);
  return () => {
    stop();
    window.removeEventListener("storage", listener);
  };
}

export function useComposerPreferences(): ComposerPreferences {
  return useSyncExternalStore(subscribe, current);
}

export function setComposerPreferences(next: ComposerPreferences): void {
  changeComposerPreferences(next, PREFERENCES);
}

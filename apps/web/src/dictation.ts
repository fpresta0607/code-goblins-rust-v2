export type DictationPhase = "idle" | "starting" | "listening" | "transcribing";
export type DictationTarget = { chatId: string; tileId: string | null };

type KeyFacts = { type: string; code: string; key: string; ctrlKey: boolean; shiftKey: boolean; altKey: boolean; metaKey: boolean; repeat: boolean };

export function dictationKey(event: KeyFacts): { action: "start" | "stop" | null; swallow: boolean } | null {
  if (event.code === "Space" && event.ctrlKey && event.shiftKey && !event.altKey && !event.metaKey) {
    if (event.type === "keydown") return { action: event.repeat ? null : "start", swallow: true };
    return { action: "stop", swallow: true };
  }
  if (event.type === "keyup" && (event.code === "Space" || event.key === "Control" || event.key === "Shift")) return { action: "stop", swallow: false };
  return null;
}

export function appendDictation(prior: string, heard: string): string {
  return [prior.trimEnd(), heard.trim()].filter(Boolean).join(" ");
}

export function dictationTarget<Target extends DictationTarget>(targets: readonly Target[], focusedTileId: string | null): Target | null {
  const focused = focusedTileId === null ? undefined : targets.find((target) => target.tileId === focusedTileId);
  return focused ?? targets.find((target) => target.tileId === null) ?? (targets.length === 1 ? targets[0] : null);
}

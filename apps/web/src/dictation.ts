export type DictationPhase = "idle" | "starting" | "listening" | "transcribing";
export type DictationPane = { kind: "ceo" } | { kind: "tile"; tileId: string } | { kind: "field" };
export type DictationTarget = { key: string; pane: DictationPane };

export const CEO_PANE: DictationPane = { kind: "ceo" };
export const FIELD_PANE: DictationPane = { kind: "field" };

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

export function dictationTarget<Target extends DictationTarget>(targets: readonly Target[], focus: { tileId: string | null; fieldKey: string | null }): Target | null {
  const field = targets.find((target) => target.pane.kind === "field" && target.key === focus.fieldKey);
  const tile = targets.find((target) => target.pane.kind === "tile" && target.pane.tileId === focus.tileId);
  const composers = targets.filter((target) => target.pane.kind !== "field");
  return field ?? tile ?? composers.find((target) => target.pane.kind === "ceo") ?? (composers.length === 1 ? composers[0] : null);
}

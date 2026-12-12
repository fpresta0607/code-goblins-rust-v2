export type EscapeAction = "close-menu" | "stop" | "none";

type EscapeState = { isMenuOpen: boolean; canStop: boolean };

export function escapeAction({ isMenuOpen, canStop }: EscapeState): EscapeAction {
  if (isMenuOpen) return "close-menu";
  return canStop ? "stop" : "none";
}

type KeyState = { key: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean };

type Selection = { start: number; end: number };

export function isInterruptKey(event: KeyState, selection: Selection): boolean {
  return event.key.toLowerCase() === "c" && event.ctrlKey && !event.metaKey && !event.shiftKey && !event.altKey && selection.start === selection.end;
}

export type EscapeAction = "close-menu" | "dismiss" | "stop" | "none";

type EscapeState = { isMenuOpen: boolean; canDismiss: boolean; canStop: boolean };

export function escapeAction({ isMenuOpen, canDismiss, canStop }: EscapeState): EscapeAction {
  if (isMenuOpen) return "close-menu";
  if (canDismiss) return "dismiss";
  return canStop ? "stop" : "none";
}

type KeyState = { key: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean };

export function isSendNowKey(event: KeyState): boolean {
  return event.key === "Enter" && (event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey;
}

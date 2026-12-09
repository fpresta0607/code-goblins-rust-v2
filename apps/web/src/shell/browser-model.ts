import { MAX_FRAME_BYTES, MAX_SENT_BYTES, type BrowserMessage, type BrowserNotice, type Driver, type KeyMessage, type PageSize, type PointerAction, type PointerButton, type PointerMessage } from "../browser-api.ts";
import { ApiError } from "../client.ts";
import { toWords } from "../stream-items.ts";
import type { ActingView, BrowserLineView, Control } from "../ui/browser/browser-types.ts";
import type { GoblinState } from "../ui/goblin-art.ts";
import { loadableFromError } from "../ui/loadable.ts";

export type BrowserStatus =
  | { kind: "opening" }
  | { kind: "live" }
  | { kind: "unserved" }
  | { kind: "stopped" }
  | { kind: "closed"; reason: string }
  | { kind: "lost" }
  | { kind: "refused"; message: string };

export type Box = { left: number; top: number; width: number; height: number };
export type GoblinIdentity = { name: string; persona: string; state: GoblinState };

type HeldKeys = { altKey: boolean; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean };
type PointerInput = HeldKeys & { clientX: number; clientY: number; button: number; buttons: number; detail: number };
type KeyInput = HeldKeys & { key: string; code: string };

const NO_BROWSER_RUNNING = 409;
const WEB_PROTOCOLS: readonly string[] = ["http:", "https:"];
const PRESSED_BUTTONS: readonly PointerButton[] = ["left", "middle", "right"];
const NO_DELTA = { x: 0, y: 0 };

export function controlAfter(control: Control, who: Driver["who"]): Control {
  if (control === "watching") return "watching";
  if (who === "owner") return "driving";
  return control === "driving" ? "watching" : "asking";
}

export function openTarget(text: string): { kind: "open"; address: string } | { kind: "refused"; reason: string } {
  const address = text.trim();
  const url = URL.canParse(address) ? new URL(address) : null;
  if (url?.protocol === "file:") return { kind: "refused", reason: "Files do not open here" };
  if (!url || !WEB_PROTOCOLS.includes(url.protocol)) return { kind: "refused", reason: "Only http and https addresses open" };
  return { kind: "open", address: url.href };
}

export function createBrowserLink(send: (text: string) => void) {
  let control: Control = "watching";
  let size: PageSize | null = null;
  let isPainting = false;
  const post = (message: BrowserMessage): boolean => {
    const text = JSON.stringify(message);
    if (new TextEncoder().encode(text).byteLength > MAX_SENT_BYTES) return false;
    send(text);
    return true;
  };
  return {
    get control() {
      return control;
    },
    get size() {
      return size;
    },
    receive(notice: BrowserNotice) {
      if (notice.type === "ready") size = { width: notice.width, height: notice.height };
      if (notice.type === "driver") control = controlAfter(control, notice.who);
    },
    frame(byteLength: number): string | null {
      if (byteLength > MAX_FRAME_BYTES) return "Frame too large";
      if (size === null || isPainting) return "Unexpected browser frame";
      isPainting = true;
      return null;
    },
    painted() {
      isPainting = false;
      post({ type: "ack" });
    },
    take() {
      if (control !== "watching") return;
      control = "asking";
      post({ type: "take" });
    },
    release() {
      if (control === "watching") return;
      control = "watching";
      post({ type: "release" });
    },
    open(text: string): string | null {
      const target = openTarget(text);
      if (target.kind === "refused") return target.reason;
      if (control === "driving" && !post({ type: "open", address: target.address })) return "Address too long";
      return null;
    },
    input(message: PointerMessage | KeyMessage) {
      if (control === "driving") post(message);
    },
  };
}
export type BrowserLink = ReturnType<typeof createBrowserLink>;

export function pagePoint(clientX: number, clientY: number, box: Box, page: PageSize): { x: number; y: number } {
  const onPage = (offset: number, shown: number, size: number) => Math.min(size - 1, Math.max(0, Math.round((offset / shown) * size)));
  return { x: onPage(clientX - box.left, box.width, page.width), y: onPage(clientY - box.top, box.height, page.height) };
}

function modifiers(keys: HeldKeys): number {
  return (keys.altKey ? 1 : 0) + (keys.ctrlKey ? 2 : 0) + (keys.metaKey ? 4 : 0) + (keys.shiftKey ? 8 : 0);
}

function heldButton(buttons: number): PointerButton {
  if (buttons & 1) return "left";
  if (buttons & 4) return "middle";
  return buttons & 2 ? "right" : "none";
}

export function pointerMessage(action: PointerAction, event: PointerInput, box: Box, page: PageSize, delta = NO_DELTA): PointerMessage {
  const isPress = action === "down" || action === "up";
  return {
    type: "pointer",
    action,
    ...pagePoint(event.clientX, event.clientY, box, page),
    button: isPress ? (PRESSED_BUTTONS[event.button] ?? "none") : heldButton(event.buttons),
    clicks: isPress ? event.detail : 0,
    delta_x: Math.round((delta.x / box.width) * page.width),
    delta_y: Math.round((delta.y / box.height) * page.height),
    modifiers: modifiers(event),
  };
}

function typedText(event: KeyInput): string {
  if (event.ctrlKey || event.metaKey) return "";
  if (event.key === "Enter") return "\r";
  return [...event.key].length === 1 ? event.key : "";
}

export function keyMessage(action: "down" | "up", event: KeyInput): KeyMessage {
  return { type: "key", action, key: event.key, code: event.code, text: action === "down" ? typedText(event) : "", modifiers: modifiers(event) };
}

function refusedCalls(refused: number, name: string | undefined): string {
  if (refused === 0) return "Goblin calls are refused";
  const calls = refused === 1 ? "call" : "calls";
  return name ? `${refused} ${calls} from ${name} refused` : `${refused} goblin ${calls} refused`;
}

export function actingView(driver: Driver, goblinFor: (chatId: string) => GoblinIdentity | null): ActingView {
  const goblin = driver.chat_id === null ? null : goblinFor(driver.chat_id);
  if (driver.who === "owner") return { lead: { kind: "icon", icon: "key" }, text: "You are in control", detail: refusedCalls(driver.refused, goblin?.name) };
  if (driver.who === "nobody") return { lead: { kind: "icon", icon: "globe" }, text: "Nobody is acting", detail: null };
  return {
    lead: { kind: "goblin", persona: goblin?.persona ?? "general", state: goblin?.state ?? "idle" },
    text: `${goblin?.name ?? "A goblin"} is driving`,
    detail: driver.tool === null ? null : toWords(driver.tool.replace(/^browser_/, "")),
  };
}

export function pageLabel(address: string, acting: ActingView | null): string {
  return [address ? `Page ${address}` : "Page", acting?.text, acting?.detail].filter((part) => typeof part === "string").join(", ");
}

export function statusLine(status: BrowserStatus): BrowserLineView | null {
  switch (status.kind) {
    case "opening":
      return { kind: "loading" };
    case "live":
      return null;
    case "unserved":
      return { kind: "note", text: "The browser is not reported yet", canReconnect: false };
    case "stopped":
      return { kind: "note", text: "No browser running", canReconnect: true };
    case "closed":
      return { kind: "note", text: status.reason ? `Browser closed: ${status.reason}` : "Browser closed", canReconnect: true };
    case "lost":
      return { kind: "note", text: "Disconnected", canReconnect: true };
    case "refused":
      return { kind: "error", text: status.message, canReconnect: true };
  }
}

export function ticketFailure(error: unknown): BrowserStatus {
  if (error instanceof ApiError && error.status === NO_BROWSER_RUNNING) return { kind: "stopped" };
  const failure = loadableFromError(error);
  return failure.status === "unavailable" ? { kind: "unserved" } : { kind: "refused", message: failure.message };
}

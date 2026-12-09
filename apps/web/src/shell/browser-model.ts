import {
  MAX_FRAME_BYTES,
  MAX_SENT_BYTES,
  MAX_TABS_EACH,
  type BrowserMessage,
  type BrowserNotice,
  type BrowserTab,
  type Driver,
  type GoTarget,
  type KeyMessage,
  type PageSize,
  type PageState,
  type PointerAction,
  type PointerButton,
  type PointerMessage,
} from "../browser-api.ts";
import type { SiteList } from "../browser-sites.ts";
import { ApiError } from "../client.ts";
import { toWords } from "../stream-items.ts";
import type { ActingView, BrowserLineView, Control, GoblinIdentity, SiteCardView, TabOwnerView, TabRowView } from "../ui/browser/browser-types.ts";
import { joinWords } from "../ui/figure-format.ts";
import { loadableFromError } from "../ui/loadable.ts";
import { memberForChat, nameOrRole, type CrewSources } from "./crew-model.ts";

export type BrowserStatus =
  | { kind: "opening" }
  | { kind: "live" }
  | { kind: "unserved" }
  | { kind: "stopped" }
  | { kind: "closed"; reason: string }
  | { kind: "lost" }
  | { kind: "refused"; message: string };

export type Box = { left: number; top: number; width: number; height: number };

export type LinkView = {
  control: Control;
  tabs: readonly BrowserTab[];
  shown: BrowserTab | null;
  page: PageState | null;
  driver: Driver | null;
  canNavigate: boolean;
  ownTabCount: number;
};

type HeldKeys = { altKey: boolean; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean };
type PointerInput = HeldKeys & { clientX: number; clientY: number; button: number; buttons: number; detail: number };
type KeyInput = HeldKeys & { key: string; code: string };

export const MAX_SITE_CARDS = 24;
const SHOWN_TITLE_LENGTH = 64;
const SHOWN_ADDRESS_LENGTH = 96;
const NO_BROWSER_RUNNING = 409;
const PRESSED_BUTTONS: readonly PointerButton[] = ["left", "middle", "right"];
const NO_DELTA = { x: 0, y: 0 };
const ORIGIN = /^[a-z][a-z0-9+.-]*:\/\/[^/?#]*/i;
const CUT_MARK = "…";
const UNKNOWN_GOBLIN: GoblinIdentity = { name: "A goblin", persona: "general", state: "idle" };
const TABS_FULL = "Four of your tabs are open";
const ADDRESS_TOO_LONG = "Address too long";

export function controlAfter(control: Control, who: Driver["who"]): Control {
  if (control === "watching") return "watching";
  if (who === "owner") return "driving";
  return control === "driving" ? "watching" : "asking";
}

export function createBrowserLink(send: (text: string) => void) {
  let control: Control = "watching";
  let size: PageSize | null = null;
  let isPainting = false;
  let tabs: readonly BrowserTab[] = [];
  let shownId: string | null = null;
  const pages = new Map<string, PageState>();
  const drivers = new Map<string, Driver>();
  const post = (message: BrowserMessage): boolean => {
    const text = JSON.stringify(message);
    if (new TextEncoder().encode(text).byteLength > MAX_SENT_BYTES) return false;
    send(text);
    return true;
  };
  const shownTab = () => tabs.find((tab) => tab.id === shownId) ?? null;
  const ownTabCount = () => tabs.filter((tab) => tab.owner === "you").length;
  const canNavigate = () => {
    const tab = shownTab();
    return tab !== null && (tab.owner === "you" || control === "driving");
  };
  const handBack = () => {
    if (control === "watching") return;
    control = "watching";
    post({ type: "release" });
  };
  const openTab = (address: string): string | null => {
    if (ownTabCount() >= MAX_TABS_EACH) return TABS_FULL;
    return post(address === "" ? { type: "tab", action: "new" } : { type: "tab", action: "new", address }) ? null : ADDRESS_TOO_LONG;
  };
  const forget = (known: Map<string, unknown>) => {
    for (const id of known.keys()) if (!tabs.some((tab) => tab.id === id)) known.delete(id);
  };
  return {
    get size() {
      return size;
    },
    view(): LinkView {
      const shown = shownTab();
      return {
        control,
        tabs,
        shown,
        page: shown ? (pages.get(shown.id) ?? null) : null,
        driver: shown ? (drivers.get(shown.id) ?? null) : null,
        canNavigate: canNavigate(),
        ownTabCount: ownTabCount(),
      };
    },
    receive(notice: BrowserNotice) {
      switch (notice.type) {
        case "ready":
          size = { width: notice.width, height: notice.height };
          return;
        case "tabs":
          if (notice.shown !== shownId) handBack();
          tabs = notice.tabs;
          shownId = notice.shown;
          forget(pages);
          forget(drivers);
          return;
        case "page":
          pages.set(notice.tab, notice);
          return;
        case "driver":
          drivers.set(notice.tab, notice);
          if (notice.tab === shownId && shownTab()?.owner === "goblin") control = controlAfter(control, notice.who);
          return;
      }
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
      if (control !== "watching" || shownTab()?.owner !== "goblin") return;
      control = "asking";
      post({ type: "take" });
    },
    release: handBack,
    go(to: GoTarget) {
      if (canNavigate()) post({ type: "go", to });
    },
    open(text: string): string | null {
      const address = text.trim();
      if (address === "") return null;
      if (shownId === null) return openTab(address);
      if (!canNavigate()) return null;
      return post({ type: "open", address }) ? null : ADDRESS_TOO_LONG;
    },
    newTab(address = ""): string | null {
      return openTab(address);
    },
    openInMyTab(): string | null {
      const tab = shownTab();
      if (tab?.owner !== "goblin") return null;
      return openTab(pages.get(tab.id)?.address ?? tab.address);
    },
    showTab(id: string) {
      if (id !== shownId && tabs.some((tab) => tab.id === id)) post({ type: "tab", action: "show", tab: id });
    },
    closeTab(id: string) {
      if (tabs.some((tab) => tab.id === id && tab.owner === "you")) post({ type: "tab", action: "close", tab: id });
    },
    input(message: PointerMessage | KeyMessage) {
      if (canNavigate()) post(message);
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

export function goblinLookup(sources: CrewSources): (chatId: string) => GoblinIdentity | null {
  return (chatId) => {
    const member = memberForChat(chatId, sources);
    return member && { name: nameOrRole(member), persona: member.persona, state: member.state };
  };
}

export function tabOwner(tab: BrowserTab, goblinFor: (chatId: string) => GoblinIdentity | null): TabOwnerView {
  if (tab.owner === "you" || tab.chat_id === null) return { kind: "you" };
  return { kind: "goblin", ...(goblinFor(tab.chat_id) ?? UNKNOWN_GOBLIN) };
}

export function cutText(text: string, max: number): string {
  const characters = Array.from(text);
  return characters.length <= max ? text : `${characters.slice(0, max - 1).join("")}${CUT_MARK}`;
}

export function shownAddress(address: string, max: number): string {
  const characters = Array.from(address);
  if (characters.length <= max) return address;
  const kept = Math.max(Array.from(ORIGIN.exec(address)?.[0] ?? "").length, max - 1);
  return `${characters.slice(0, kept).join("")}${CUT_MARK}`;
}

export function tabRows(tabs: readonly BrowserTab[], shownId: string | null, goblinFor: (chatId: string) => GoblinIdentity | null): TabRowView[] {
  return tabs.map((tab) => {
    const address = shownAddress(tab.address, SHOWN_ADDRESS_LENGTH);
    return { id: tab.id, title: tab.title ? cutText(tab.title, SHOWN_TITLE_LENGTH) : address, address, owner: tabOwner(tab, goblinFor), isShown: tab.id === shownId };
  });
}

export function addressMark(page: PageState | null): string | null {
  return page?.local === false ? "Not a site of this project" : null;
}

function ownerWords(owner: TabOwnerView): string {
  return owner.kind === "you" ? "your tab" : `${owner.name}'s tab`;
}

export function pageLabel(address: string, owner: TabOwnerView, acting: ActingView | null): string {
  const page = [address ? `Page ${address}` : "Page", `in ${ownerWords(owner)}`].join(" ");
  return [page, acting?.text, acting?.detail].filter((part) => typeof part === "string").join(", ");
}

export function siteCards(
  list: SiteList,
  projectName: (projectId: string) => string,
  goblinFor: (chatId: string) => GoblinIdentity | null,
  timeZone?: string,
): SiteCardView[] {
  const clock = new Intl.DateTimeFormat("en-US", { hour: "numeric", minute: "2-digit", timeZone });
  return list.sites.slice(0, MAX_SITE_CARDS).map((site) => {
    const name = site.name === null ? shownAddress(site.address, SHOWN_ADDRESS_LENGTH) : cutText(site.name, SHOWN_TITLE_LENGTH);
    const project = projectName(site.project_id);
    const goblins = site.goblins.flatMap((chatId) => goblinFor(chatId) ?? []);
    const isAnswering = site.answers !== false;
    const when = !isAnswering ? `Not answering since ${clock.format(site.checked_at_ms)}` : site.picture ? `Captured ${clock.format(site.picture.taken_at_ms)}` : null;
    const label = [name, project, goblins.length > 0 ? joinWords(goblins.map((goblin) => goblin.name)) : null, when].filter((part) => part !== null).join(", ");
    return { id: site.id, name, project, goblins, isAnswering, when, label, pictureDigest: site.picture?.sha256 ?? null };
  });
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

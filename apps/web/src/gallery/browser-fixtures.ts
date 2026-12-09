import type { BrowserTab, Driver } from "../browser-api";
import type { Site } from "../browser-sites";
import { actingView, addressMark, siteCards, statusLine, tabOwner, tabRows, type BrowserStatus } from "../shell/browser-model";
import type { ActingView, BrowserLineView, GoblinIdentity } from "../ui/browser/browser-types";

const PIP: GoblinIdentity = { name: "Pip", persona: "builder", state: "working" };
const MOSS: GoblinIdentity = { name: "Moss", persona: "reviewer", state: "idle" };
const goblinFor = (chatId: string) => (chatId === "pip-chat" ? PIP : chatId === "moss-chat" ? MOSS : null);
const driver = (who: Driver["who"], tool: string | null, refused = 0): Driver => ({ type: "driver", tab: "pip-1", who, chat_id: "pip-chat", tool, refused });
const acting = (shown: Driver): ActingView => actingView(shown, goblinFor);

function lineOf(status: BrowserStatus): BrowserLineView {
  const line = statusLine(status);
  if (!line) throw new Error("A live browser shows no line.");
  return line;
}

export const SAMPLE_ADDRESS = "http://localhost:3000/login";
export const OWN_ADDRESS = "http://localhost:3000/";
export const UNLISTED_ADDRESS = "http://127.0.0.1:5173/";
export const FILE_ADDRESS = "file:///etc/hosts";
export const FILE_REFUSAL = "Files do not open here";
export const PIP_CLICKING = acting(driver("goblin", "browser_click"));
export const NOBODY = acting(driver("nobody", null));
export const YOU = acting(driver("owner", null));
export const YOU_REFUSING = acting(driver("owner", "browser_click", 2));

const PIP_TAB: BrowserTab = { id: "pip-1", owner: "goblin", chat_id: "pip-chat", title: "Sign in", address: SAMPLE_ADDRESS };
const MY_TAB: BrowserTab = { id: "you-1", owner: "you", chat_id: null, title: "Maple Lane Bakery", address: OWN_ADDRESS };
const VITE_TAB: BrowserTab = { id: "you-2", owner: "you", chat_id: null, title: "Vite app", address: UNLISTED_ADDRESS };
const MOSS_TAB: BrowserTab = { id: "moss-1", owner: "goblin", chat_id: "moss-chat", title: `Account settings and billing history for every workspace you manage today`, address: "http://localhost:3000/settings/billing/history?workspace=all&page=2" };

export const PIP_OWNER = tabOwner(PIP_TAB, goblinFor);
export const IDLE_PIP_OWNER = tabOwner(PIP_TAB, () => ({ ...PIP, state: "idle" }));
export const TAB_ROWS = tabRows([PIP_TAB, MOSS_TAB, MY_TAB, VITE_TAB], PIP_TAB.id, goblinFor);
export const UNLISTED_MARK = addressMark({ type: "page", tab: VITE_TAB.id, address: UNLISTED_ADDRESS, can_back: false, can_forward: false, local: false, started_by_chat_id: null });

export const LINES = {
  opening: lineOf({ kind: "opening" }),
  unserved: lineOf({ kind: "unserved" }),
  stopped: lineOf({ kind: "stopped" }),
  closed: lineOf({ kind: "closed", reason: "the session ended" }),
  lost: lineOf({ kind: "lost" }),
  refused: lineOf({ kind: "refused", message: "Unexpected browser message" }),
};

const TAKEN_AT = Date.UTC(2026, 11, 9, 10, 40);
const SITE: Site = {
  id: "maple",
  project_id: "atlas",
  quest_id: null,
  address: "http://localhost:3000/",
  name: "Maple Lane Bakery",
  name_from: "profile",
  started_by: { kind: "goblin", id: "pip-chat" },
  goblins: ["pip-chat", "moss-chat"],
  answers: true,
  checked_at_ms: TAKEN_AT,
  picture: { sha256: "a".repeat(64), width: 640, height: 400, taken_at_ms: TAKEN_AT },
};

export const SITE_CARDS = siteCards(
  {
    scannedAtMs: TAKEN_AT,
    isTruncated: false,
    sites: [
      SITE,
      { ...SITE, id: "quiet", project_id: "studio", name: null, name_from: null, address: "http://localhost:4100/", goblins: [], answers: false, checked_at_ms: TAKEN_AT + 240_000 },
      { ...SITE, id: "long", name: `<b>Order history</b> ${"for every branch and every season ".repeat(4)}`, name_from: "page", goblins: ["pip-chat"] },
      { ...SITE, id: "new", project_id: "studio", name: "Studio docs", picture: null, answers: null, goblins: [] },
    ],
  },
  (projectId) => (projectId === "atlas" ? "Atlas" : "Studio"),
  goblinFor,
  "UTC",
);

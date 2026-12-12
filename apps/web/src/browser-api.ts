import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { createRequester, SOCKET_TICKET } from "./client.ts";

export const BROWSER_PROTOCOL = "goblins-browser";
export const MAX_FRAME_BYTES = 512 * 1024;
export const MAX_SENT_BYTES = 4 * 1024;
export const MAX_TABS_EACH = 4;
export const MAX_TITLE_LENGTH = 256;
export const MAX_ADDRESS_LENGTH = 4096;

const pixels = z.number().int().min(1).max(16384);
const CONTROL_CHARACTERS = /[\u0000-\u001f\u007f]/;
export const ADDRESS_FORMAT_CHARACTERS = /[\u0000-\u001f\u007f\u200e\u200f\u202a-\u202e\u2066-\u2069]/;
const tabId = z.string().regex(/^[A-Za-z0-9._~-]{1,64}$/);
const chatId = z.string().min(1);
const plainText = (max: number) =>
  z
    .string()
    .max(max)
    .refine((text) => !CONTROL_CHARACTERS.test(text));
const title = plainText(MAX_TITLE_LENGTH);
const address = z
  .string()
  .max(MAX_ADDRESS_LENGTH)
  .refine((text) => !ADDRESS_FORMAT_CHARACTERS.test(text));

const ticketSchema = z.object({ ticket: z.string().regex(SOCKET_TICKET), path: z.string() });
export type BrowserTicket = z.infer<typeof ticketSchema>;

const driverSchema = z
  .object({
    type: z.literal("driver"),
    tab: tabId,
    who: z.enum(["goblin", "owner", "nobody"]),
    chat_id: chatId.nullable(),
    tool: z.string().min(1).nullable(),
    refused: z.number().int().nonnegative(),
  })
  .strict();
export type Driver = z.infer<typeof driverSchema>;

const tabSchema = z.object({ id: tabId, owner: z.enum(["you", "goblin"]), chat_id: chatId.nullable(), title, address }).strict();
export type BrowserTab = z.infer<typeof tabSchema>;

const tabsSchema = z.object({ type: z.literal("tabs"), tabs: boundedArray(tabSchema, 2 * MAX_TABS_EACH), shown: tabId.nullable() }).strict();
type TabsNotice = z.infer<typeof tabsSchema>;

const pageSchema = z
  .object({
    type: z.literal("page"),
    tab: tabId,
    address,
    can_back: z.boolean(),
    can_forward: z.boolean(),
    local: z.boolean().nullable(),
    started_by_chat_id: chatId.nullable(),
  })
  .strict();
export type PageState = z.infer<typeof pageSchema>;

function areTabsWhole({ tabs, shown }: TabsNotice): boolean {
  const ids = new Set(tabs.map((tab) => tab.id));
  const count = (owner: BrowserTab["owner"]) => tabs.filter((tab) => tab.owner === owner).length;
  return (
    ids.size === tabs.length &&
    tabs.every((tab) => (tab.owner === "goblin") === (tab.chat_id !== null)) &&
    count("you") <= MAX_TABS_EACH &&
    count("goblin") <= MAX_TABS_EACH &&
    (shown === null ? tabs.length === 0 : ids.has(shown))
  );
}

const noticeSchema = z
  .discriminatedUnion("type", [
    z.object({ type: z.literal("ready"), width: pixels, height: pixels }).strict(),
    tabsSchema,
    pageSchema,
    driverSchema,
    z.object({ type: z.literal("closed"), reason: z.string() }).strict(),
    z.object({ type: z.literal("refused"), address: plainText(MAX_ADDRESS_LENGTH), reason: z.string().min(1) }).strict(),
  ])
  .refine((notice) => notice.type !== "tabs" || areTabsWhole(notice));
export type BrowserNotice = z.infer<typeof noticeSchema>;

export type PageSize = { width: number; height: number };
export type PointerAction = "down" | "up" | "move" | "wheel";
export type PointerButton = "none" | "left" | "middle" | "right";
export type PointerMessage = {
  type: "pointer";
  action: PointerAction;
  x: number;
  y: number;
  button: PointerButton;
  clicks: number;
  delta_x: number;
  delta_y: number;
  modifiers: number;
};
export type KeyMessage = { type: "key"; action: "down" | "up"; key: string; code: string; text: string; modifiers: number };
export type GoTarget = "back" | "forward" | "reload";
export type TabMessage = { type: "tab"; action: "show" | "close"; tab: string } | { type: "tab"; action: "new"; address?: string };
export type BrowserMessage =
  | { type: "ack" }
  | { type: "take" }
  | { type: "release" }
  | { type: "open"; address: string }
  | { type: "go"; to: GoTarget }
  | TabMessage
  | PointerMessage
  | KeyMessage;

const segment = encodeURIComponent;

export function socketPath(projectId: string): string {
  return `/v2/browsers/${segment(projectId)}/ws`;
}

export function createBrowserClient(token: string) {
  const request = createRequester(token);
  return {
    ticket: async (projectId: string): Promise<BrowserTicket> => {
      const ticket = ticketSchema.safeParse(await request(`/browsers/${segment(projectId)}/ticket`, {}));
      if (!ticket.success || ticket.data.path !== socketPath(projectId)) throw new Error("The controller returned a browser this screen does not understand.");
      return ticket.data;
    },
  };
}
export type BrowserClient = ReturnType<typeof createBrowserClient>;

export function readNotice(text: string): BrowserNotice | null {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  const result = noticeSchema.safeParse(value);
  return result.success ? result.data : null;
}

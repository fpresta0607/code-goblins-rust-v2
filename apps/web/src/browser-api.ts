import { z } from "zod";
import { createRequester, SOCKET_TICKET } from "./client.ts";

export const BROWSER_PROTOCOL = "goblins-browser";
export const MAX_FRAME_BYTES = 512 * 1024;
export const MAX_SENT_BYTES = 4 * 1024;

const pixels = z.number().int().min(1).max(16384);

const ticketSchema = z.object({ ticket: z.string().regex(SOCKET_TICKET), path: z.string() });
export type BrowserTicket = z.infer<typeof ticketSchema>;

const driverSchema = z.object({
  type: z.literal("driver"),
  who: z.enum(["goblin", "owner", "nobody"]),
  chat_id: z.string().min(1).nullable(),
  tool: z.string().min(1).nullable(),
  refused: z.number().int().nonnegative(),
});
export type Driver = z.infer<typeof driverSchema>;

const noticeSchema = z.discriminatedUnion("type", [
  z.object({ type: z.literal("ready"), width: pixels, height: pixels }),
  z.object({ type: z.literal("page"), address: z.string() }),
  driverSchema,
  z.object({ type: z.literal("closed"), reason: z.string() }),
  z.object({ type: z.literal("refused"), address: z.string(), reason: z.string().min(1) }),
]);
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
export type BrowserMessage = { type: "ack" } | { type: "take" } | { type: "release" } | { type: "open"; address: string } | PointerMessage | KeyMessage;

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

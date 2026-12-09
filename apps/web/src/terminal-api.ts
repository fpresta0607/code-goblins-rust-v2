import { z } from "zod";
import { createRequester } from "./client.ts";

export const TERMINAL_PROTOCOL = "goblins-terminal";
const MAX_INPUT_BYTES = 64 * 1024;

const dimension = z.number().int().min(1).max(1000);

const sessionSchema = z.object({
  id: z.string().min(1),
  cwd: z.string(),
  address: z.string().nullable(),
  launch_state: z.string().min(1),
  queue_reasons: z.array(z.object({ code: z.string(), message: z.string() })),
  last_error: z.string().nullable(),
  unresolved_operations: z.array(z.object({ operation_id: z.string(), kind: z.string(), state: z.string() })).default([]),
  created_at_ms: z.number(),
});
export type TerminalSession = z.infer<typeof sessionSchema>;

const ticketSchema = z.object({
  ticket: z.string().regex(/^[A-Za-z0-9._~-]+$/),
  protocol: z.literal(TERMINAL_PROTOCOL),
  path: z.string(),
  observe: z.boolean(),
});
export type TerminalTicket = z.infer<typeof ticketSchema>;

const noticeSchema = z.discriminatedUnion("type", [
  z.object({ type: z.literal("ready"), cols: dimension, rows: dimension, observe: z.boolean() }),
  z.object({ type: z.literal("size"), cols: dimension, rows: dimension, leader: z.boolean() }),
  z.object({ type: z.literal("closed"), reason: z.unknown() }),
]);
export type TerminalNotice = z.infer<typeof noticeSchema>;

export type TerminalStart = { id: string; cwd: string; argv: readonly string[] };

export type TerminalFrame =
  | { type: "input"; data: string }
  | { type: "resize"; cols: number; rows: number }
  | { type: "focus"; focused: boolean }
  | { type: "credit"; bytes: number }
  | { type: "close" };

function checked<Output>(schema: z.ZodType<Output, z.ZodTypeDef, unknown>, value: unknown): Output {
  const result = schema.safeParse(value);
  if (!result.success) throw new Error("The controller returned a terminal this screen does not understand.");
  return result.data;
}

const segment = encodeURIComponent;

export function socketPath(sessionId: string): string {
  return `/v2/sessions/${segment(sessionId)}/terminal/ws`;
}

export function createTerminalClient(token: string) {
  const request = createRequester(token);
  return {
    sessions: async (signal?: AbortSignal) => checked(z.object({ sessions: z.array(sessionSchema) }), await request("/sessions", undefined, signal)).sessions,
    start: async (start: TerminalStart) => checked(z.object({ session: sessionSchema }), await request("/sessions", start)).session,
    ticket: async (sessionId: string, cols: number, rows: number, observe: boolean) => {
      const ticket = checked(ticketSchema, await request(`/sessions/${segment(sessionId)}/terminal/ticket`, { cols, rows, observe }));
      if (ticket.path !== socketPath(sessionId)) throw new Error("The controller returned a terminal this screen does not understand.");
      return ticket;
    },
  };
}
export type TerminalClient = ReturnType<typeof createTerminalClient>;

export function terminalSocketUrl(path: string, pageAddress: string): string {
  const url = new URL(path, pageAddress);
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  return url.href;
}

export function readNotice(text: string): TerminalNotice | null {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  const result = noticeSchema.safeParse(value);
  return result.success ? result.data : null;
}

export function inputFrame(data: string): TerminalFrame | null {
  return new TextEncoder().encode(data).byteLength > MAX_INPUT_BYTES ? null : { type: "input", data };
}

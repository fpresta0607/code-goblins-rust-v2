import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { createRequester } from "./client.ts";

export const MAX_QR_SVG_BYTES = 64 * 1024;
export const MAX_DEVICE_LABEL = 128;

const CROCKFORD_CODE = /^[0-9A-HJKMNP-TV-Z]{12}$/;
const XML_DECLARATION = /^<\?xml\s[^<>]*\?>/;
const SVG_OPEN_TAG = /^<svg\s[^<>]*>/;
const SVG_NAMESPACE = /\sxmlns=(["'])http:\/\/www\.w3\.org\/2000\/svg\1/;
const CONTROL_CHARACTER = /[\u0000-\u001f\u007f]/;

const id = z.string().min(1);
const timestamp = z.number().int().nonnegative();

function isHttpsOrigin(text: string): boolean {
  return URL.canParse(text) && new URL(text).protocol === "https:" && new URL(text).origin === text;
}

function isPhoneAddress(text: string): boolean {
  if (!URL.canParse(text)) return false;
  const address = new URL(text);
  return address.protocol === "https:" && address.username === "" && address.password === "" && address.search === "" && address.hash === "" && !text.includes("#") && !text.includes("?");
}

function isSvgDocument(text: string): boolean {
  if (new TextEncoder().encode(text).length > MAX_QR_SVG_BYTES) return false;
  const root = text.trim().replace(XML_DECLARATION, "").trimStart();
  const openTag = SVG_OPEN_TAG.exec(root)?.[0];
  return openTag !== undefined && SVG_NAMESPACE.test(openTag) && root.endsWith("</svg>");
}

const listenerSchema = z
  .object({
    port: z.number().int().min(1).max(65535),
    origin: z.string().refine(isHttpsOrigin).nullable(),
    running: z.boolean(),
  })
  .refine((listener) => listener.origin !== null || !listener.running);
export type PhoneListener = z.infer<typeof listenerSchema>;

const deviceSchema = z.object({
  id,
  label: z
    .string()
    .min(1)
    .max(MAX_DEVICE_LABEL)
    .refine((label) => !CONTROL_CHARACTER.test(label)),
  kind: z.literal("owner_phone"),
  created_at_ms: timestamp,
  expires_at_ms: timestamp,
  idle_expires_at_ms: timestamp.nullable(),
  last_seen_at_ms: timestamp.nullable(),
  status: z.enum(["pending", "paired", "revoked", "expired"]),
  push: z.boolean(),
});
export type PhoneDevice = z.infer<typeof deviceSchema>;

const reportSchema = z.object({
  listener: listenerSchema,
  devices: boundedArray(deviceSchema, 1024).refine((devices) => new Set(devices.map((device) => device.id)).size === devices.length),
  push: z.object({ enabled: z.boolean() }),
});
export type PhoneReport = z.infer<typeof reportSchema>;

const pairingSchema = z.object({
  id,
  code: z.string().regex(CROCKFORD_CODE),
  expires_at_ms: timestamp,
  address: z.string().refine(isPhoneAddress),
  qr_svg: z.string().refine(isSvgDocument),
});
export type PhonePairing = z.infer<typeof pairingSchema>;

function parse<Output>(schema: z.ZodType<Output, z.ZodTypeDef, unknown>, value: unknown): Output {
  const result = schema.safeParse(value);
  if (!result.success) throw new Error("The controller returned a phone reply this screen does not understand.");
  return result.data;
}

export function createPhoneClient(token: string) {
  const request = createRequester(token);
  return {
    phone: async (signal?: AbortSignal) => parse(reportSchema, await request("/phone", undefined, signal)),
    setUp: async (origin: string, port: number) => parse(z.object({ listener: listenerSchema }), await request("/phone/setup", { origin, port })).listener,
    pair: async (label: string) => parse(z.object({ pairing: pairingSchema }), await request("/phone/pairing", { label })).pairing,
    revoke: async (deviceId: string) => {
      const { device } = parse(z.object({ device: deviceSchema }), await request(`/phone/devices/${encodeURIComponent(deviceId)}/revoke`, {}));
      if (device.id !== deviceId) throw new Error("The controller returned a phone reply this screen does not understand.");
      return device;
    },
  };
}

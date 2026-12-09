import type { PhoneDevice, PhoneListener, PhonePairing, PhoneReport } from "../phone-api.ts";
import { formatAgo, formatDay } from "../ui/figure-format.ts";

type OriginEntry ={ kind: "origin"; origin: string } | { kind: "refused"; problem: string };
export type DeviceRow = { id: string; label: string; detail: string; canRevoke: boolean };

const DEFAULT_HTTPS_PORT = "443";
const PORT_TEXT = /^\d{1,5}$/;
const CODE_GROUP = /.{4}/g;
const LIVE_STATUSES: readonly PhoneDevice["status"][] = ["pending", "paired"];

export function listenerLine(listener: PhoneListener): { name: string; detail: string } {
  if (listener.origin === null) return { name: "Not set up", detail: `port ${listener.port}` };
  return { name: listener.running ? "Running" : "Not running", detail: listener.origin };
}

export function readOriginEntry(text: string): OriginEntry {
  const refused: OriginEntry = { kind: "refused", problem: "Not an https address" };
  const trimmed = text.trim();
  if (!URL.canParse(trimmed)) return refused;
  const address = new URL(trimmed);
  const isBareOrigin = address.username === "" && address.password === "" && address.pathname === "/" && !trimmed.includes("?") && !trimmed.includes("#");
  return address.protocol === "https:" && address.hostname !== "" && isBareOrigin ? { kind: "origin", origin: address.origin } : refused;
}

export function readPortEntry(text: string): number | null {
  const trimmed = text.trim();
  if (!PORT_TEXT.test(trimmed)) return null;
  const port = Number(trimmed);
  return port >= 1 && port <= 65535 ? port : null;
}

export function groupedCode(code: string): string {
  return (code.match(CODE_GROUP) ?? [code]).join("-");
}

export function qrPictureAddress(svg: string): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

export function isPairingLive(pairing: PhonePairing, devices: readonly PhoneDevice[], now: number): boolean {
  const status = devices.find((device) => device.id === pairing.id)?.status ?? "pending";
  return now < pairing.expires_at_ms && status === "pending";
}

export function expiryLine(pairing: PhonePairing, timeZone?: string): string {
  return `Expires ${new Intl.DateTimeFormat("en-US", { hour: "numeric", minute: "2-digit", timeZone }).format(pairing.expires_at_ms)}`;
}

export function serveCommand(listener: PhoneListener): string {
  const httpsPort = listener.origin === null ? DEFAULT_HTTPS_PORT : new URL(listener.origin).port || DEFAULT_HTTPS_PORT;
  return `tailscale serve --bg --https=${httpsPort} http://127.0.0.1:${listener.port}`;
}

function deviceDetail(device: PhoneDevice, isPushEnabled: boolean, now: number, timeZone?: string): string {
  if (device.status === "pending") return "waiting for its code";
  const paired = `paired ${formatDay(device.created_at_ms, timeZone)}`;
  const seen = device.last_seen_at_ms === null ? "never seen" : `seen ${formatAgo(device.last_seen_at_ms, now)}`;
  if (device.status === "paired") return [paired, seen, isPushEnabled && device.push ? "push on" : "no push"].join(", ");
  return device.last_seen_at_ms === null ? `${device.status}, never used` : [device.status, paired, seen].join(", ");
}

export function deviceRows(report: PhoneReport, now: number, timeZone?: string): DeviceRow[] {
  const isLive = (device: PhoneDevice) => LIVE_STATUSES.includes(device.status);
  return [...report.devices]
    .sort((a, b) => Number(isLive(b)) - Number(isLive(a)) || b.created_at_ms - a.created_at_ms)
    .map((device) => ({
      id: device.id,
      label: device.label,
      detail: deviceDetail(device, report.push.enabled, now, timeZone),
      canRevoke: isLive(device),
    }));
}

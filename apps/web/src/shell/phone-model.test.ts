import assert from "node:assert/strict";
import test from "node:test";
import type { PhoneDevice, PhoneListener, PhonePairing, PhoneReport } from "../phone-api.ts";
import { deviceRows, expiryLine, groupedCode, isPairingLive, listenerLine, qrPictureAddress, readOriginEntry, readPortEntry, serveCommand } from "./phone-model.ts";

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
const NOW = Date.UTC(2026, 11, 9, 21, 42);
const ORIGIN = "https://box.example.ts.net";
const CODE = ["7K3M", "Q9XD", "2HRT"].join("");

const listener = (change: Partial<PhoneListener> = {}): PhoneListener => ({ port: 47100, origin: ORIGIN, running: true, ...change });
const device = (change: Partial<PhoneDevice> = {}): PhoneDevice => ({
  id: "phone-1",
  label: "Pocket phone",
  kind: "owner_phone",
  created_at_ms: Date.UTC(2026, 11, 8, 9, 0),
  expires_at_ms: NOW + 29 * DAY,
  idle_expires_at_ms: NOW + 7 * DAY,
  last_seen_at_ms: NOW - 5 * MINUTE,
  status: "paired",
  push: true,
  ...change,
});
const pairing = (change: Partial<PhonePairing> = {}): PhonePairing => ({
  id: "phone-2",
  code: CODE,
  expires_at_ms: NOW + 10 * MINUTE,
  address: `${ORIGIN}/`,
  qr_svg: '<svg xmlns="http://www.w3.org/2000/svg"><rect width="1" height="1"/></svg>',
  ...change,
});
const report = (devices: readonly PhoneDevice[], isPushEnabled = true): PhoneReport => ({ listener: listener(), devices: [...devices], push: { enabled: isPushEnabled } });

const LISTENER_LINES: readonly (readonly [string, PhoneListener, { name: string; detail: string }])[] = [
  ["with no address is not set up", listener({ origin: null, running: false }), { name: "Not set up", detail: "port 47100" }],
  ["that runs says so with its address", listener(), { name: "Running", detail: ORIGIN }],
  ["that stopped says so with its address", listener({ running: false }), { name: "Not running", detail: ORIGIN }],
];

for (const [name, given, expected] of LISTENER_LINES) {
  test(`a listener ${name}`, () => {
    assert.deepEqual(listenerLine(given), expected);
  });
}

const ACCEPTED_ORIGINS: readonly (readonly [string, string])[] = [
  [ORIGIN, ORIGIN],
  [`${ORIGIN}/`, ORIGIN],
  [`  ${ORIGIN}  `, ORIGIN],
  ["https://box.example.ts.net:8443", "https://box.example.ts.net:8443"],
  ["https://box.example.ts.net:443/", ORIGIN],
  ["HTTPS://Box.Example.TS.net", ORIGIN],
];

for (const [text, origin] of ACCEPTED_ORIGINS) {
  test(`the address ${JSON.stringify(text)} is sent as ${origin}`, () => {
    assert.deepEqual(readOriginEntry(text), { kind: "origin", origin });
  });
}

const REFUSED_ORIGINS: readonly string[] = [
  "",
  "   ",
  "box.example.ts.net",
  "http://box.example.ts.net",
  "ftp://box.example.ts.net",
  "javascript:alert(1)",
  "https://box.example.ts.net/phone",
  "https://box.example.ts.net/?code=1",
  "https://box.example.ts.net/#code=1",
  "https://owner:pass@box.example.ts.net",
  "https://owner@box.example.ts.net",
  "https://",
];

for (const text of REFUSED_ORIGINS) {
  test(`the address ${JSON.stringify(text)} is refused in the page before it is sent`, () => {
    assert.deepEqual(readOriginEntry(text), { kind: "refused", problem: "Not an https address" });
  });
}

const PORTS: readonly (readonly [string, number | null])[] = [
  ["47100", 47100],
  [" 8080 ", 8080],
  ["1", 1],
  ["65535", 65535],
  ["0", null],
  ["65536", null],
  ["-1", null],
  ["47100.5", null],
  ["1e3", null],
  ["0x50", null],
  ["port", null],
  ["", null],
];

for (const [text, port] of PORTS) {
  test(`the port ${JSON.stringify(text)} reads as ${port}`, () => {
    assert.equal(readPortEntry(text), port);
  });
}

test("a code is shown in three groups of four", () => {
  assert.equal(groupedCode(CODE), "7K3M-Q9XD-2HRT");
});

test("the picture is drawn from a data address that holds the document and no markup of the page", () => {
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" onload="parent.owned=1"><script>parent.owned=2</script></svg>';
  const address = qrPictureAddress(svg);
  const prefix = "data:image/svg+xml;charset=utf-8,";
  assert.ok(address.startsWith(prefix));
  assert.equal(decodeURIComponent(address.slice(prefix.length)), svg);
  assert.doesNotMatch(address.slice(prefix.length), /[<>"'#\s]/);
});

const LIVENESS: readonly (readonly [string, PhonePairing, readonly PhoneDevice[], number, boolean])[] = [
  ["waits for its phone before it expires", pairing(), [device({ id: "phone-2", status: "pending" })], NOW, true],
  ["is shown before the engine lists its device", pairing(), [device()], NOW, true],
  ["is gone the moment it expires", pairing(), [device({ id: "phone-2", status: "pending" })], NOW + 10 * MINUTE, false],
  ["is gone after it expires", pairing(), [], NOW + 11 * MINUTE, false],
  ["is gone once a phone used it", pairing(), [device({ id: "phone-2", status: "paired" })], NOW, false],
  ["is gone once it is revoked", pairing(), [device({ id: "phone-2", status: "revoked" })], NOW, false],
  ["is gone once the engine voids it", pairing(), [device({ id: "phone-2", status: "expired" })], NOW, false],
];

for (const [name, given, devices, now, expected] of LIVENESS) {
  test(`a pairing code ${name}`, () => {
    assert.equal(isPairingLive(given, devices, now), expected);
  });
}

test("the expiry reads as the time of day it runs out", () => {
  assert.equal(expiryLine(pairing(), "UTC"), "Expires 9:52 PM");
});

const SERVE_COMMANDS: readonly (readonly [string, PhoneListener, string])[] = [
  ["a listener not set up serves on the default https port", listener({ origin: null, running: false }), "tailscale serve --bg --https=443 http://127.0.0.1:47100"],
  ["an address on the default port", listener(), "tailscale serve --bg --https=443 http://127.0.0.1:47100"],
  ["an address on its own port", listener({ origin: "https://box.example.ts.net:8443", port: 51234 }), "tailscale serve --bg --https=8443 http://127.0.0.1:51234"],
];

for (const [name, given, command] of SERVE_COMMANDS) {
  test(`the tailscale command for ${name} serves the loopback port inside the tailnet and never funnels`, () => {
    assert.equal(serveCommand(given), command);
    assert.doesNotMatch(serveCommand(given), /funnel/);
  });
}

test("each device says its status, when it was paired, when it was last seen and whether it has push", () => {
  const rows = deviceRows(
    report([
      device(),
      device({ id: "phone-3", label: "Old phone", status: "revoked", push: false, last_seen_at_ms: NOW - 2 * DAY, created_at_ms: Date.UTC(2026, 10, 2, 9, 0) }),
      device({ id: "phone-4", label: "Work phone", push: false, last_seen_at_ms: null }),
      device({ id: "phone-5", label: "Travel phone", status: "expired", last_seen_at_ms: NOW - 31 * DAY, created_at_ms: Date.UTC(2026, 9, 1, 9, 0) }),
      device({ id: "phone-2", label: "Next phone", status: "pending", push: false, last_seen_at_ms: null, created_at_ms: NOW - MINUTE }),
      device({ id: "phone-6", label: "Lost code", status: "expired", push: false, last_seen_at_ms: null, created_at_ms: Date.UTC(2026, 8, 1, 9, 0) }),
    ]),
    NOW,
    "UTC",
  );
  assert.deepEqual(rows, [
    { id: "phone-2", label: "Next phone", detail: "waiting for its code", canRevoke: true },
    { id: "phone-1", label: "Pocket phone", detail: "paired Dec 8, seen 5 minutes ago, push on", canRevoke: true },
    { id: "phone-4", label: "Work phone", detail: "paired Dec 8, never seen, no push", canRevoke: true },
    { id: "phone-3", label: "Old phone", detail: "revoked, paired Nov 2, seen 2 days ago", canRevoke: false },
    { id: "phone-5", label: "Travel phone", detail: "expired, paired Oct 1, seen 31 days ago", canRevoke: false },
    { id: "phone-6", label: "Lost code", detail: "expired, never used", canRevoke: false },
  ]);
});

test("a device's push reads off while the engine has push turned off", () => {
  const [row] = deviceRows(report([device()], false), NOW, "UTC");
  assert.equal(row.detail, "paired Dec 8, seen 5 minutes ago, no push");
});

test("a device seen within the minute was seen just now", () => {
  const [row] = deviceRows(report([device({ last_seen_at_ms: NOW - 10_000 })]), NOW, "UTC");
  assert.equal(row.detail, "paired Dec 8, seen just now, push on");
});

test("a label is kept as the owner wrote it", () => {
  const label = '<img src=x onerror="parent.owned=1">';
  assert.equal(deviceRows(report([device({ label })]), NOW, "UTC")[0].label, label);
});

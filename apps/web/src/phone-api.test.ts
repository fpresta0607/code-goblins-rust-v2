import assert from "node:assert/strict";
import test from "node:test";
import { ApiError } from "./client.ts";
import { createPhoneClient, MAX_QR_SVG_BYTES } from "./phone-api.ts";

type Call = { path: string; options: RequestInit };

async function withResponses<Result>(responses: readonly { status?: number; body: unknown }[], run: (calls: Call[]) => Promise<Result>): Promise<Result> {
  const calls: Call[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (input, options) => {
    const response = responses[calls.length] ?? responses[responses.length - 1];
    calls.push({ path: String(input), options: options ?? {} });
    return new Response(JSON.stringify(response.body), { status: response.status ?? 200 });
  };
  try {
    return await run(calls);
  } finally {
    globalThis.fetch = original;
  }
}

const OWNER = ["owner", "pass"].join("-");
const CODE = ["7K3M", "Q9XD", "2HRT"].join("");
const QR_SVG = '<?xml version="1.0" standalone="yes"?><svg xmlns="http://www.w3.org/2000/svg" version="1.1" width="29" height="29" viewBox="0 0 29 29"><rect width="29" height="29" fill="#fff"/><path fill="#000" d="M1 1h7v7H1Z"/></svg>';

const DEVICE = {
  id: "phone-1",
  label: "Pocket phone",
  kind: "owner_phone",
  created_at_ms: 1_000,
  expires_at_ms: 2_000,
  idle_expires_at_ms: 1_500,
  last_seen_at_ms: 1_200,
  status: "paired",
  push: true,
};
const REPORT = {
  listener: { port: 47100, origin: "https://box.example.ts.net", running: true },
  devices: [DEVICE, { ...DEVICE, id: "phone-2", status: "pending", idle_expires_at_ms: null, last_seen_at_ms: null, push: false }],
  push: { enabled: true },
};
const PAIRING = { id: "phone-2", code: CODE, expires_at_ms: 3_000, address: "https://box.example.ts.net/", qr_svg: QR_SVG };

test("the phone report is read with the owner's header and kept as the engine reported it", async () => {
  await withResponses([{ body: { ...REPORT, extra: "dropped" } }], async (calls) => {
    const report = await createPhoneClient(OWNER).phone();
    assert.equal(calls[0].path, "/v2/phone");
    assert.equal(calls[0].options.method, "GET");
    assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), OWNER);
    assert.deepEqual(report, REPORT);
  });
});

test("a listener that is not set up has no address", async () => {
  const listener = { port: 47100, origin: null, running: false };
  await withResponses([{ body: { ...REPORT, listener, devices: [] } }], async () => {
    assert.deepEqual((await createPhoneClient(OWNER).phone()).listener, listener);
  });
});

const changed = (change: Record<string, unknown>) => ({ ...REPORT, ...change });
const withListener = (change: Record<string, unknown>) => changed({ listener: { ...REPORT.listener, ...change } });
const withDevice = (change: Record<string, unknown>) => changed({ devices: [{ ...DEVICE, ...change }] });

const REFUSED_REPORTS: readonly (readonly [string, unknown])[] = [
  ["an address over plain http", withListener({ origin: "http://box.example.ts.net" })],
  ["an address with a path", withListener({ origin: "https://box.example.ts.net/phone" })],
  ["an address with a trailing slash", withListener({ origin: "https://box.example.ts.net/" })],
  ["an address with a name and password", withListener({ origin: "https://owner:pass@box.example.ts.net" })],
  ["a listener running at no address", withListener({ origin: null, running: true })],
  ["port zero", withListener({ port: 0 })],
  ["a port past 65535", withListener({ port: 65_536 })],
  ["a port written as text", withListener({ port: "47100" })],
  ["no port", withListener({ port: undefined })],
  ["a device of another kind", withDevice({ kind: "tablet" })],
  ["a device in an unknown state", withDevice({ status: "lost" })],
  ["a device with an empty label", withDevice({ label: "" })],
  ["a device label over 128 characters", withDevice({ label: "a".repeat(129) })],
  ["a device label with a line break", withDevice({ label: "Pocket\nphone" })],
  ["a device whose push is not a yes or no", withDevice({ push: "on" })],
  ["a negative time", withDevice({ last_seen_at_ms: -1 })],
  ["two devices with one id", changed({ devices: [DEVICE, DEVICE] })],
  ["no push switch", changed({ push: undefined })],
  ["no devices", changed({ devices: undefined })],
];

for (const [name, body] of REFUSED_REPORTS) {
  test(`a phone report with ${name} is refused`, async () => {
    await withResponses([{ body }], async () => {
      await assert.rejects(createPhoneClient(OWNER).phone(), /does not understand/);
    });
  });
}

test("a route the engine does not serve yet stays a 404 the tile can tell apart", async () => {
  await withResponses([{ status: 404, body: { error: "not found" } }], async () => {
    await assert.rejects(createPhoneClient(OWNER).phone(), (error) => error instanceof ApiError && error.status === 404);
  });
});

test("setting the address sends the origin and the port alone and reads the listener back", async () => {
  const listener = { port: 47100, origin: "https://box.example.ts.net", running: true };
  await withResponses([{ body: { listener } }], async (calls) => {
    assert.deepEqual(await createPhoneClient(OWNER).setUp("https://box.example.ts.net", 47100), listener);
    assert.equal(calls[0].path, "/v2/phone/setup");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { origin: "https://box.example.ts.net", port: 47100 });
  });
});

test("the engine's refusal of an address reaches the tile in its own words", async () => {
  await withResponses([{ status: 400, body: { error: "port 80 is reserved; choose one from 1024 to 65535" } }], async () => {
    await assert.rejects(createPhoneClient(OWNER).setUp("https://box.example.ts.net", 80), /^Error: port 80 is reserved; choose one from 1024 to 65535$/);
  });
});

test("pairing sends the label alone and reads the code, the address, the picture and the expiry", async () => {
  await withResponses([{ body: { pairing: PAIRING } }], async (calls) => {
    assert.deepEqual(await createPhoneClient(OWNER).pair("Pocket phone"), PAIRING);
    assert.equal(calls[0].path, "/v2/phone/pairing");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { label: "Pocket phone" });
  });
});

const withPairing = (change: Record<string, unknown>) => ({ pairing: { ...PAIRING, ...change } });

const REFUSED_PAIRINGS: readonly (readonly [string, unknown])[] = [
  ["a code in lower case", withPairing({ code: CODE.toLowerCase() })],
  ["a code already split into groups", withPairing({ code: "7K3M-Q9XD-2HRT" })],
  ["a code eleven characters long", withPairing({ code: CODE.slice(1) })],
  ["a code with letters Crockford base32 leaves out", withPairing({ code: "7K3MQ9XD2HRI" })],
  ["a code with the letter U", withPairing({ code: "7K3MQ9XD2HRU" })],
  ["an address over plain http", withPairing({ address: "http://box.example.ts.net/" })],
  ["an address carrying a fragment", withPairing({ address: `https://box.example.ts.net/#code=${CODE}` })],
  ["an address carrying a query", withPairing({ address: `https://box.example.ts.net/?code=${CODE}` })],
  ["an address with a name and password", withPairing({ address: "https://owner:pass@box.example.ts.net/" })],
  ["a picture that is a web page", withPairing({ qr_svg: "<html><body><svg xmlns=\"http://www.w3.org/2000/svg\"></svg></body></html>" })],
  ["a picture with a document type", withPairing({ qr_svg: '<!DOCTYPE svg [<!ENTITY a "a">]><svg xmlns="http://www.w3.org/2000/svg"></svg>' })],
  ["a picture outside the SVG namespace", withPairing({ qr_svg: "<svg><rect/></svg>" })],
  ["a picture cut short", withPairing({ qr_svg: '<svg xmlns="http://www.w3.org/2000/svg"><rect/>' })],
  ["a picture with text after it", withPairing({ qr_svg: `${QR_SVG}<img src=x>` })],
  ["an empty picture", withPairing({ qr_svg: "" })],
  ["a picture past the size bound", withPairing({ qr_svg: QR_SVG.replace("</svg>", `<desc>${"x".repeat(MAX_QR_SVG_BYTES)}</desc></svg>`) })],
  ["no expiry", withPairing({ expires_at_ms: undefined })],
  ["no id", withPairing({ id: "" })],
];

for (const [name, body] of REFUSED_PAIRINGS) {
  test(`a pairing with ${name} is refused without the code in the message`, async () => {
    await withResponses([{ body }], async () => {
      await assert.rejects(createPhoneClient(OWNER).pair("Pocket phone"), (error) => error instanceof Error && /does not understand/.test(error.message) && !error.message.includes(CODE));
    });
  });
}

test("a picture just inside the size bound is read", async () => {
  const filler = "x".repeat(MAX_QR_SVG_BYTES - new TextEncoder().encode(QR_SVG).length - "<desc></desc>".length);
  const qr_svg = QR_SVG.replace("</svg>", `<desc>${filler}</desc></svg>`);
  assert.equal(new TextEncoder().encode(qr_svg).length, MAX_QR_SVG_BYTES);
  await withResponses([{ body: withPairing({ qr_svg }) }], async () => {
    assert.equal((await createPhoneClient(OWNER).pair("Pocket phone")).qr_svg, qr_svg);
  });
});

test("a picture that carries a script is still an SVG document: the page keeps it inert by drawing it as an image", async () => {
  const qr_svg = '<svg xmlns="http://www.w3.org/2000/svg" onload="parent.owned=1"><script>parent.owned=2</script><rect width="1" height="1"/></svg>';
  await withResponses([{ body: withPairing({ qr_svg }) }], async () => {
    assert.equal((await createPhoneClient(OWNER).pair("Pocket phone")).qr_svg, qr_svg);
  });
});

test("revoking posts an empty body to the device's escaped path and reads the device back", async () => {
  const device = { ...DEVICE, id: "phone 1/a", status: "revoked", push: false };
  await withResponses([{ body: { device } }], async (calls) => {
    assert.deepEqual(await createPhoneClient(OWNER).revoke("phone 1/a"), device);
    assert.equal(calls[0].path, "/v2/phone/devices/phone%201%2Fa/revoke");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), {});
  });
});

test("a revoke answered with another device is refused", async () => {
  await withResponses([{ body: { device: { ...DEVICE, id: "phone-9", status: "revoked" } } }], async () => {
    await assert.rejects(createPhoneClient(OWNER).revoke("phone-1"), /does not understand/);
  });
});

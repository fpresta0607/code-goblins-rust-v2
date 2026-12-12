import assert from "node:assert/strict";
import { test } from "node:test";
import { OWNER_TOKEN_KEY, expiredSession, openOwnerSession, ownerSessionRefused, ownerToken, type OwnerPage } from "./owner-session.ts";

const TOKEN = "owner-session-test";
const CODE = "0123456789abcdef".repeat(4);

type Reply = { status: number; body?: unknown } | "unreachable";

function fakePage(hash: string, replies: Record<string, Reply>, stored: Record<string, string> = {}) {
  const events: string[] = [];
  const items = new Map(Object.entries(stored));
  const location = { hash, pathname: "/", search: "" };
  const page: OwnerPage = {
    location,
    history: {
      state: null,
      replaceState: (_state, _unused, address) => {
        events.push(`address ${String(address)}`);
        location.hash = new URL(String(address), "http://127.0.0.1").hash;
      },
    },
    storage: {
      getItem: (key) => items.get(key) ?? null,
      setItem: (key, value) => void items.set(key, value),
      removeItem: (key) => void items.delete(key),
    },
    fetch: async (input, init) => {
      const path = String(input);
      events.push(`${init?.method ?? "GET"} ${path}`);
      const reply = replies[path];
      if (reply === undefined || reply === "unreachable") throw new TypeError("Failed to fetch");
      return new Response(JSON.stringify(reply.body ?? {}), { status: reply.status });
    },
  };
  return { page, events, items, location };
}

test("a launch code leaves the address before it is redeemed and its token stays in session storage", async () => {
  const { page, events, items, location } = fakePage(`#launch=${CODE}`, { "/v2/launch": { status: 200, body: { token: TOKEN } } });

  const session = await openOwnerSession(page);

  assert.deepEqual(session, { isOpen: true });
  assert.deepEqual(events, ["address /", "POST /v2/launch"]);
  assert.equal(location.hash, "");
  assert.equal(items.get(OWNER_TOKEN_KEY), TOKEN);
  assert.equal(ownerToken(), TOKEN);
});

test("the redeem request carries only the code", async () => {
  const { page } = fakePage(`#launch=${CODE}`, {});
  const sent: RequestInit[] = [];
  const fetchCode = page.fetch;
  page.fetch = async (input, init) => {
    if (init) sent.push(init);
    return fetchCode(input, init);
  };

  await openOwnerSession(page);

  assert.equal(sent[0].body, JSON.stringify({ code: CODE }));
  assert.equal(new Headers(sent[0].headers).get("X-Goblins-Token"), null);
});

for (const [name, reply] of [
  ["refused", { status: 403, body: { error: "launch code refused" } }],
  ["answered without a token", { status: 200, body: {} }],
  ["unreachable", "unreachable"],
] as const) {
  test(`a launch code that is ${name} closes the session and clears the stored token`, async () => {
    const { page, items } = fakePage(`#launch=${CODE}`, { "/v2/launch": reply }, { [OWNER_TOKEN_KEY]: TOKEN });

    const session = await openOwnerSession(page);

    assert.deepEqual(session, { isOpen: false, isShell: false });
    assert.equal(items.has(OWNER_TOKEN_KEY), false);
  });
}

for (const [hash, kept, isShell] of [
  [`#launch=${CODE}`, "/", false],
  [`#launch=${CODE}&shell`, "/", true],
  [`#legacy&launch=${CODE}`, "/#legacy", false],
] as const) {
  test(`the address ${hash.replace(CODE, "<code>")} keeps ${kept}`, async () => {
    const { page, events } = fakePage(hash, { "/v2/launch": { status: 403 } });

    const session = await openOwnerSession(page);

    assert.equal(events[0], `address ${kept}`);
    assert.deepEqual(session, { isOpen: false, isShell });
  });
}

test("a refused browser session asks for a new launch until one succeeds", async () => {
  const { page } = fakePage("", { "/v2/resources": { status: 200 } }, { [OWNER_TOKEN_KEY]: TOKEN });
  await openOwnerSession(page);

  const message = ownerSessionRefused();
  const expired = expiredSession();
  const next = fakePage(`#launch=${CODE}`, { "/v2/launch": { status: 200, body: { token: TOKEN } } });
  await openOwnerSession(next.page);

  assert.equal(message, "The engine restarted. Run goblinsd open.");
  assert.equal(expired, "browser");
  assert.equal(expiredSession(), null);
});

test("the shell's mark is remembered for the tab", async () => {
  const first = fakePage(`#launch=${CODE}&shell`, { "/v2/launch": { status: 200, body: { token: TOKEN } } });
  await openOwnerSession(first.page);
  const reloaded = fakePage("", { "/v2/resources": { status: 403 } }, Object.fromEntries(first.items));

  const session = await openOwnerSession(reloaded.page);

  assert.deepEqual(session, { isOpen: false, isShell: true });
});

for (const [name, reply, isOpen] of [
  ["accepted", { status: 200, body: {} }, true],
  ["unreachable", "unreachable", true],
  ["refused as stale", { status: 403 }, false],
] as const) {
  test(`a reload whose stored token is ${name} is ${isOpen ? "open" : "closed"}`, async () => {
    const { page, events, items } = fakePage("", { "/v2/resources": reply }, { [OWNER_TOKEN_KEY]: TOKEN });

    const session = await openOwnerSession(page);

    assert.equal(session.isOpen, isOpen);
    assert.deepEqual(events, ["GET /v2/resources"]);
    assert.equal(items.has(OWNER_TOKEN_KEY), isOpen);
  });
}

test("storage that refuses writes keeps the session for this page only", async () => {
  const { page } = fakePage(`#launch=${CODE}`, { "/v2/launch": { status: 200, body: { token: TOKEN } } });
  page.storage.setItem = () => {
    throw new DOMException("The quota has been exceeded.", "QuotaExceededError");
  };

  const session = await openOwnerSession(page);

  assert.deepEqual(session, { isOpen: true });
  assert.equal(ownerToken(), TOKEN);
  assert.equal(page.storage.getItem(OWNER_TOKEN_KEY), null);
});

test("a closed session holds no token", async () => {
  await openOwnerSession(fakePage(`#launch=${CODE}`, { "/v2/launch": { status: 200, body: { token: TOKEN } } }).page);

  await openOwnerSession(fakePage(`#launch=${CODE}`, { "/v2/launch": { status: 403 } }).page);

  assert.equal(ownerToken(), "");
});

test("a tab with no code and no token fetches nothing", async () => {
  const { page, events } = fakePage("#legacy", {});

  const session = await openOwnerSession(page);

  assert.deepEqual(session, { isOpen: false, isShell: false });
  assert.deepEqual(events, []);
});

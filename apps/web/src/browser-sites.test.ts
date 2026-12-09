import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import test from "node:test";
import { createSitesClient, readSites, SITE_PICTURE } from "./browser-sites.ts";
import { ApiError } from "./client.ts";

const OWNER = ["owner", "pass"].join("-");
const PICTURE_BYTES = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 4]);
const DIGEST = createHash("sha256").update(PICTURE_BYTES).digest("hex");

const SITE = {
  id: "site-atlas-3000",
  project_id: "atlas",
  quest_id: "login-quest",
  address: "http://localhost:3000/",
  name: "Atlas",
  name_from: "profile",
  started_by: { kind: "goblin", id: "pip-chat" },
  goblins: ["pip-chat"],
  answers: true,
  checked_at_ms: 2_000,
  picture: { sha256: DIGEST, width: 640, height: 400, taken_at_ms: 1_000 },
};
const LIST = { scanned_at_ms: 3_000, truncated: false, sites: [SITE] };
const withSite = (change: Record<string, unknown>) => ({ ...LIST, sites: [{ ...SITE, ...change }] });

test("a list in the design's shape reads whole", () => {
  assert.deepEqual(readSites(LIST), { scannedAtMs: 3_000, isTruncated: false, sites: [{ ...SITE, quest_id: "login-quest", name: "Atlas" }] });
});

test("a site with no name and no quest reads with both empty", () => {
  const read = readSites(withSite({ name: undefined, name_from: null, quest_id: undefined }));
  assert.equal(read.sites[0].name, null);
  assert.equal(read.sites[0].quest_id, null);
  assert.equal(readSites(withSite({ name: null, name_from: null, quest_id: null })).sites[0].name, null);
});

test("a site that does not answer keeps its picture", () => {
  const read = readSites(withSite({ answers: false }));
  assert.equal(read.sites[0].answers, false);
  assert.deepEqual(read.sites[0].picture, SITE.picture);
});

const REFUSED: readonly (readonly [string, unknown])[] = [
  ["a list with an unknown field", { ...LIST, html: "<b>x</b>" }],
  ["a site with an unknown field", withSite({ html: "<b>x</b>" })],
  ["a picture with an unknown field", withSite({ picture: { ...SITE.picture, url: "https://example.org/x.jpg" } })],
  ["a starter with an unknown field", withSite({ started_by: { kind: "goblin", id: "pip-chat", pid: 4 } })],
  ["a list with no scan time", { truncated: false, sites: [] }],
  ["a list that is not a list", { ...LIST, sites: {} }],
  ["a name with no source", withSite({ name_from: null })],
  ["a source with no name", withSite({ name: null })],
  ["a name from somewhere else", withSite({ name_from: "goblin" })],
  ["an empty name", withSite({ name: "" })],
  ["a name of 257 characters", withSite({ name: "n".repeat(257) })],
  ["a name with a line break", withSite({ name: `Atlas${String.fromCharCode(10)}Sign in` })],
  ["an address of 4097 characters", withSite({ address: `http://localhost/${"a".repeat(4080)}` })],
  ["an address that reverses its own reading", withSite({ address: "http://localhost:3000/‮gpj.exe" })],
  ["a picture that is not 640 by 400", withSite({ picture: { ...SITE.picture, width: 800, height: 500 } })],
  ["a picture named by something other than its digest", withSite({ picture: { ...SITE.picture, sha256: "../../keys" } })],
  ["a starter that is someone else", withSite({ started_by: { kind: "owner", id: "x" } })],
  ["an answer that is text", withSite({ answers: "yes" })],
  ["a site id with a slash", withSite({ id: "a/b" })],
  ["a goblin named by nothing", withSite({ goblins: [""] })],
  ["a negative check time", withSite({ checked_at_ms: -1 })],
  ["more than 1024 sites", { ...LIST, sites: Array.from({ length: 1025 }, (_, index) => ({ ...SITE, id: `site-${index}` })) }],
];

for (const [name, value] of REFUSED) {
  test(`${name} is refused`, () => {
    assert.throws(() => readSites(value), /sites this screen does not understand/);
  });
}

type Call = { path: string; options: RequestInit };

async function withResponse<Result>(response: () => Response, run: (calls: Call[]) => Promise<Result>): Promise<Result> {
  const calls: Call[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (input, options) => {
    calls.push({ path: String(input), options: options ?? {} });
    return response();
  };
  try {
    return await run(calls);
  } finally {
    globalThis.fetch = original;
  }
}

test("the sites are asked for with the owner's header only", async () => {
  await withResponse(
    () => new Response(JSON.stringify(LIST)),
    async (calls) => {
      const read = await createSitesClient(OWNER).sites();
      assert.equal(calls[0].path, "/v2/browsers/sites");
      assert.equal(calls[0].options.method, "GET");
      assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), OWNER);
      assert.equal(read.sites.length, 1);
    },
  );
});

test("sites the engine does not serve fail with 404", async () => {
  await withResponse(
    () => new Response("", { status: 404 }),
    async () => {
      await assert.rejects(createSitesClient(OWNER).sites(), (error: unknown) => error instanceof ApiError && error.status === 404);
    },
  );
});

const pictureResponse = (headers: Record<string, string> = {}, bytes: Uint8Array<ArrayBuffer> = PICTURE_BYTES) => () =>
  new Response(bytes, {
    headers: { "content-type": "image/jpeg", "x-goblins-sha256": createHash("sha256").update(bytes).digest("hex"), "x-goblins-image-width": "640", "x-goblins-image-height": "400", ...headers },
  });

test("a picture is asked for by its digest and read as a 640 by 400 JPEG", async () => {
  await withResponse(pictureResponse(), async (calls) => {
    const picture = await createSitesClient(OWNER).picture(DIGEST);
    assert.equal(calls[0].path, `/v2/browsers/sites/pictures/${DIGEST}`);
    assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), OWNER);
    assert.deepEqual({ width: picture.width, height: picture.height, sha256: picture.sha256 }, { ...SITE_PICTURE, sha256: DIGEST });
  });
});

const BAD_PICTURES: readonly (readonly [string, () => Response])[] = [
  ["another picture than the one asked for", pictureResponse({}, new Uint8Array([0xff, 0xd8, 9]))],
  ["a PNG", pictureResponse({ "content-type": "image/png" })],
  ["another size", pictureResponse({ "x-goblins-image-width": "800", "x-goblins-image-height": "500" })],
  ["a picture over 192 KiB", pictureResponse({}, new Uint8Array(192 * 1024 + 1))],
];

for (const [name, response] of BAD_PICTURES) {
  test(`${name} is refused as a site's picture`, async () => {
    await withResponse(response, async () => {
      await assert.rejects(createSitesClient(OWNER).picture(DIGEST));
    });
  });
}

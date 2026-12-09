import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import test from "node:test";
import { ApiError } from "./client.ts";
import { createProjectClient } from "./project-api.ts";
import { loadableFromError } from "./ui/loadable.ts";

type Call = { path: string; options: RequestInit };
type Reply = { status?: number; body: unknown; headers?: Record<string, string>; raw?: Uint8Array<ArrayBuffer> };

async function withResponses<Result>(responses: readonly Reply[], run: (calls: Call[]) => Promise<Result>): Promise<Result> {
  const calls: Call[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (input, options) => {
    const response = responses[calls.length] ?? responses[responses.length - 1];
    calls.push({ path: String(input), options: options ?? {} });
    return new Response(response.raw ?? JSON.stringify(response.body), { status: response.status ?? 200, headers: response.headers });
  };
  try {
    return await run(calls);
  } finally {
    globalThis.fetch = original;
  }
}

const HEAD = "4f2a91c8d0b6e3a17c55e2f09b8d4a6e1c3b7f20";
const SHA = "a".repeat(64);
const client = createProjectClient("token");
const bodyOf = (call: Call) => JSON.parse(String(call.options.body));

test("changes are read for one project and carry the branch, the status and the diff", async () => {
  const changes = { head: HEAD, branch: "fix/login", summary: " M src/main.rs", diff: "diff --git a/src/main.rs b/src/main.rs", truncated: false };
  await withResponses([{ body: changes }], async (calls) => {
    assert.deepEqual(await client.changes("task login"), changes);
    assert.equal(calls[0].path, "/v2/projects/task%20login/changes");
    assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), "token");
  });
});

test("changes with a head that is not a commit are refused", async () => {
  await withResponses([{ body: { head: "main", branch: null, summary: "", diff: "", truncated: false } }], async () => {
    await assert.rejects(client.changes("atlas"), /does not understand/);
  });
});

test("a file is read by its path inside the project", async () => {
  await withResponses([{ body: { path: "src/a b.rs", content: "fn main() {}\n", sha256: SHA } }], async (calls) => {
    assert.equal((await client.file("atlas", "src/a b.rs")).content, "fn main() {}\n");
    assert.equal(calls[0].path, "/v2/projects/atlas/file?path=src%2Fa%20b.rs");
  });
});

test("a file the engine refuses keeps the engine's words", async () => {
  await withResponses([{ status: 400, body: { error: "file exceeds the preview size limit" } }], async () => {
    await assert.rejects(client.file("atlas", "big.log"), (error: unknown) => error instanceof ApiError && error.status === 400 && error.message === "file exceeds the preview size limit");
  });
});

const PNG = new Uint8Array(Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a8ioAAAAASUVORK5CYII=", "base64"));
const PNG_DIGEST = createHash("sha256").update(PNG).digest("hex");
const OVERSIZE = new Uint8Array(8 * 1024 * 1024 + 1);
const SVG = new Uint8Array(Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>'));
const pictureHeaders = (digest: string, type = "image/png", width = "1", height = "1") => ({ "content-type": type, "x-goblins-sha256": digest, "x-goblins-image-width": width, "x-goblins-image-height": height });

test("a picture arrives with its size once its bytes match the engine's digest", async () => {
  await withResponses([{ body: null, raw: PNG, headers: pictureHeaders(PNG_DIGEST) }], async (calls) => {
    const picture = await client.picture("atlas", "docs/logo.png");
    assert.deepEqual({ width: picture.width, height: picture.height, size: picture.blob.size, sha256: picture.sha256 }, { width: 1, height: 1, size: PNG.byteLength, sha256: PNG_DIGEST });
    assert.equal(calls[0].path, "/v2/projects/atlas/image?path=docs%2Flogo.png");
  });
});

const BAD_PICTURES: readonly { name: string; reply: Reply }[] = [
  { name: "bytes that do not match the digest", reply: { body: null, raw: PNG, headers: pictureHeaders(SHA) } },
  { name: "a type that is not a raster picture", reply: { body: null, raw: PNG, headers: pictureHeaders(PNG_DIGEST, "image/svg+xml") } },
  { name: "SVG markup served as a picture", reply: { body: null, raw: SVG, headers: pictureHeaders(createHash("sha256").update(SVG).digest("hex"), "image/svg+xml") } },
  { name: "an HTML body", reply: { body: null, raw: SVG, headers: pictureHeaders(createHash("sha256").update(SVG).digest("hex"), "text/html") } },
  { name: "a side wider than the bound", reply: { body: null, raw: PNG, headers: pictureHeaders(PNG_DIGEST, "image/png", "20000", "1") } },
  { name: "more pixels than the bound", reply: { body: null, raw: PNG, headers: pictureHeaders(PNG_DIGEST, "image/png", "8000", "8000") } },
  { name: "a size that is not a whole number", reply: { body: null, raw: PNG, headers: pictureHeaders(PNG_DIGEST, "image/png", "1.5", "1") } },
  { name: "more bytes than the bound", reply: { body: null, raw: OVERSIZE, headers: pictureHeaders(createHash("sha256").update(OVERSIZE).digest("hex")) } },
];

for (const { name, reply } of BAD_PICTURES) {
  test(`a picture with ${name} is refused`, async () => {
    await withResponses([reply], async () => {
      await assert.rejects(client.picture("atlas", "logo.png"));
    });
  });
}

test("a picture the engine refuses keeps the engine's words", async () => {
  await withResponses([{ status: 400, body: { error: "only bounded PNG and JPEG raster previews are supported" } }], async () => {
    await assert.rejects(client.picture("atlas", "logo.png"), (error: unknown) => error instanceof ApiError && error.message === "only bounded PNG and JPEG raster previews are supported");
  });
});

test("commit, ship and merge each send one operation and the engine's own record comes back", async () => {
  const commit = { operation_id: "c1", project_id: "atlas", branch: "fix/login", state: "committed", head: HEAD, fingerprint: "tree", error: null, fence: 1, created_at_ms: 1 };
  const ship = { operation_id: "s1", project_id: "atlas", gate_id: "g1", head: HEAD, state: "created", url: "https://example.org/pull/4", error: null, created_at_ms: 1, fence: 2 };
  const merge = { operation_id: "m1", project_id: "atlas", gate_id: "g1", head: HEAD, url: "https://example.org/pull/4", state: "merged", auto: false, error: null, fence: 3, created_at_ms: 1 };
  await withResponses([{ body: { commit } }, { body: { ship } }, { body: { merge } }], async (calls) => {
    assert.equal((await client.commit("atlas", { operation_id: "c1", branch: "fix/login", message: "Fix login", expected_fingerprint: "tree" })).state, "committed");
    assert.equal((await client.ship("atlas", { operation_id: "s1", gate_id: "g1", title: "Fix login" })).url, "https://example.org/pull/4");
    assert.equal((await client.merge("atlas", { operation_id: "m1", ship_operation_id: "s1", gate_id: "g1", expected_head: HEAD })).state, "merged");
    assert.deepEqual(calls.map((call) => [call.options.method, call.path]), [
      ["POST", "/v2/projects/atlas/commit"],
      ["POST", "/v2/projects/atlas/ship"],
      ["POST", "/v2/projects/atlas/merge"],
    ]);
    assert.deepEqual(bodyOf(calls[0]), { operation_id: "c1", branch: "fix/login", message: "Fix login", expected_fingerprint: "tree" });
    assert.deepEqual(bodyOf(calls[1]), { operation_id: "s1", gate_id: "g1", title: "Fix login", body: "", draft: true });
    assert.deepEqual(bodyOf(calls[2]), { operation_id: "m1", ship_operation_id: "s1", gate_id: "g1", expected_head: HEAD, auto: false, ready: true });
  });
});

for (const url of ["javascript:alert(1)", "http://example.org/pull/4", "file:///etc/hosts"]) {
  test(`a ship record that links to ${url} is refused`, async () => {
    const ship = { operation_id: "s1", project_id: "atlas", gate_id: "g1", head: HEAD, state: "created", url, error: null, created_at_ms: 1, fence: 2 };
    await withResponses([{ body: { ship } }], async () => {
      await assert.rejects(client.ship("atlas", { operation_id: "s1", gate_id: "g1", title: "Fix login" }), /does not understand/);
    });
  });
}

const PROPOSED: readonly { name: string; call: () => Promise<unknown>; path: string }[] = [
  { name: "history", call: () => client.history("atlas"), path: "/v2/projects/atlas/history" },
  { name: "a commit's diff", call: () => client.commitDiff("atlas", HEAD), path: `/v2/projects/atlas/history/${HEAD}` },
  { name: "permissions", call: () => client.permissions("atlas"), path: "/v2/projects/atlas/permissions" },
  { name: "notes", call: () => client.notes("atlas"), path: "/v2/projects/atlas/notes" },
];

for (const { name, call, path } of PROPOSED) {
  test(`${name} the engine does not serve yet reads as not reported`, async () => {
    await withResponses([{ status: 404, body: { error: "not found" } }], async (calls) => {
      const error = await call().catch((failure: unknown) => failure);
      assert.equal(calls[0].path, path);
      assert.deepEqual(loadableFromError(error), { status: "unavailable" });
    });
  });
}

test("history lists commits newest first as the engine sends them", async () => {
  const commits = [{ id: HEAD, subject: "Fix login", author: "Pip", committed_at_ms: 2 }];
  await withResponses([{ body: { commits, truncated: false } }], async () => {
    assert.deepEqual(await client.history("atlas"), { commits, truncated: false });
  });
});

test("a saved edit is bound to the revision it was made on, and a note to its line", async () => {
  const note = { id: "n1", path: "src/main.rs", line: 4, text: "Why here?", head: HEAD, created_at_ms: 3 };
  await withResponses([{ body: { file: { path: "src/main.rs", content: "new\n", sha256: SHA } } }, { body: { note } }], async (calls) => {
    assert.equal((await client.saveFile("atlas", { operation_id: "e1", path: "src/main.rs", expected_sha256: "b".repeat(64), content: "new\n" })).sha256, SHA);
    assert.deepEqual(await client.addNote("atlas", { operation_id: "n1", path: "src/main.rs", line: 4, head: HEAD, text: "Why here?" }), note);
    assert.deepEqual(bodyOf(calls[0]), { operation_id: "e1", path: "src/main.rs", expected_sha256: "b".repeat(64), content: "new\n" });
    assert.equal(calls[1].path, "/v2/projects/atlas/notes");
  });
});

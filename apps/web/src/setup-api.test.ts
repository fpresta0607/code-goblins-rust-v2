import assert from "node:assert/strict";
import test from "node:test";
import { ApiError } from "./client.ts";
import { createSetupClient } from "./setup-api.ts";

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

const GIT = { id: "git", name: "Git", found: true, version: "2.43.0", detail: null, is_current: null };
const PASTA = { id: "pasta", name: "pasta", found: false, version: null, detail: "pasta was not found", is_current: null };
const HERDR = { id: "herdr_core", name: "Herdr Core", found: true, version: "0.1.23", detail: "requires 0.1.23", is_current: true };
const INSTALL = { id: "install", title: "Install pasta", prepares: ["pasta"], needs_administrator: true, by_hand: null };
const REPORT = { dependencies: [GIT, PASTA, HERDR], preparation: [INSTALL], ceo: { assigned: false, project_id: null, chat_id: null }, projects: { registered: 0 } };

test("the setup is read with the owner's token and keeps only the machine", async () => {
  await withResponses([{ body: REPORT }], async (calls) => {
    const report = await createSetupClient("token").status();
    assert.equal(calls[0].path, "/v2/setup");
    assert.equal(calls[0].options.method, "GET");
    assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), "token");
    assert.deepEqual(report, { dependencies: [GIT, PASTA, HERDR].map((dependency) => ({ ...dependency, installed: null })), preparation: [INSTALL] });
  });
});

test("an engine that does not say whether a program is current is read as not judged", async () => {
  const { is_current: _dropped, ...older } = GIT;
  await withResponses([{ body: { dependencies: [older], preparation: [] } }], async () => {
    const report = await createSetupClient("token").status();
    assert.equal(report.dependencies[0].is_current, null);
  });
});

test("a part waiting in Goblins's own folder for the next start is read with its version", async () => {
  const waiting = { ...HERDR, version: "0.1.20", is_current: false, installed: "0.1.23" };
  await withResponses([{ body: { dependencies: [waiting], preparation: [] } }], async () => {
    const report = await createSetupClient("token").status();
    assert.equal(report.dependencies[0].installed, "0.1.23");
  });
});

test("one press for Herdr Core and the browser carries its operation and comes back with the setup looked at again", async () => {
  const OPEN_AGAIN = { id: "open_again", title: "Open Code Goblins again", prepares: ["herdr_core"], needs_administrator: false, by_hand: "close Code Goblins and open it again" };
  const looked = { ...HERDR, version: "0.1.20", is_current: false, installed: "0.1.23" };
  await withResponses([{ body: { prepared: { outcome: "installed" }, dependencies: [looked], preparation: [OPEN_AGAIN] } }], async (calls) => {
    const answer = await createSetupClient("token").installParts("press-1");
    assert.equal(calls[0].path, "/v2/setup/parts");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { operation_id: "press-1" });
    assert.deepEqual(answer, { prepared: { outcome: "installed" }, report: { dependencies: [looked], preparation: [OPEN_AGAIN] } });
  });
});

test("a press for Herdr Core and the browser that failed keeps its plain reason and the setup it left", async () => {
  const reason = "Herdr Core was not installed: the download does not match its pinned SHA-256";
  const offered = { id: "parts", title: "Update Herdr Core", prepares: ["herdr_core"], needs_administrator: false, by_hand: null };
  await withResponses([{ body: { prepared: { outcome: "failed", reason }, dependencies: [HERDR], preparation: [offered] } }], async () => {
    const answer = await createSetupClient("token").installParts("press-2");
    assert.deepEqual(answer.prepared, { outcome: "failed", reason });
    assert.deepEqual(answer.report.preparation, [offered]);
  });
});

test("a press answer without the setup looked at again is refused", async () => {
  await withResponses([{ body: { prepared: { outcome: "installed" } } }], async () => {
    await assert.rejects(createSetupClient("token").installParts("press-3"), /does not understand/);
  });
});

test("a setup this build does not understand is refused", async () => {
  const broken = { ...REPORT, preparation: [{ ...INSTALL, prepares: "pasta" }] };
  await withResponses([{ body: broken }], async () => {
    await assert.rejects(createSetupClient("token").status(), /does not understand/);
  });
});

test("one press asks for the install step and nothing else", async () => {
  await withResponses([{ body: { prepared: { outcome: "installed" } } }], async (calls) => {
    const prepared = await createSetupClient("token").install();
    assert.equal(calls[0].path, "/v2/setup/prepare");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { step: "install" });
    assert.deepEqual(prepared, { outcome: "installed" });
  });
});

for (const outcome of ["refused", "failed"] as const) {
  test(`an install that was ${outcome} comes back with its reason`, async () => {
    await withResponses([{ body: { prepared: { outcome, reason: "the administrator password was not given" } } }], async () => {
      assert.deepEqual(await createSetupClient("token").install(), { outcome, reason: "the administrator password was not given" });
    });
  });
}

test("an outcome this build does not know is refused", async () => {
  await withResponses([{ body: { prepared: { outcome: "maybe" } } }], async () => {
    await assert.rejects(createSetupClient("token").install(), /does not understand/);
  });
});

test("a refusal from the engine keeps its status", async () => {
  await withResponses([{ status: 409, body: { error: "nothing is missing that Goblins can install on this machine" } }], async () => {
    const refusal = await createSetupClient("token").install().catch((error: unknown) => error);
    assert.ok(refusal instanceof ApiError);
    assert.equal(refusal.status, 409);
  });
});

test("a device the engine refuses setup to, such as a phone, reads no setup rather than an error", async () => {
  await withResponses([{ status: 403, body: { error: "phones cannot read setup" } }], async () => {
    assert.equal(await createSetupClient("token").statusHere(), null);
  });
});

test("any other failure to read setup is still an error", async () => {
  await withResponses([{ status: 500, body: { error: "the engine broke" } }], async () => {
    const failure = await createSetupClient("token").statusHere().catch((error: unknown) => error);
    assert.ok(failure instanceof ApiError);
    assert.equal(failure.status, 500);
  });
});

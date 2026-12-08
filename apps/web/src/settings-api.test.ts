import assert from "node:assert/strict";
import test from "node:test";
import type { z } from "zod";
import { ApiError } from "./client.ts";
import * as fixtures from "./gallery/settings-fixtures.ts";
import {
  accountSchema,
  agentModelsSchema,
  agentOverviewSchema,
  ceoChoiceSchema,
  connectorSchema,
  createSettingsClient,
  environmentSchema,
  goblinContextSchema,
  installedAgentSchema,
  playbookSchema,
  projectSchema,
  providerKeySchema,
  registryAgentSchema,
  storageReportSchema,
  updatesReportSchema,
  usageReportSchema,
} from "./settings-api.ts";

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

const each = <Item>(schema: z.ZodType<Item, z.ZodTypeDef, unknown>, items: readonly Item[]) => items.map((item) => [schema, item] as const);

const FIXTURE_CASES: readonly (readonly [z.ZodType<unknown, z.ZodTypeDef, unknown>, unknown])[] = [
  ...each(updatesReportSchema, [fixtures.UPDATES_NONE, fixtures.UPDATES_ONE, fixtures.UPDATES_TWO, fixtures.UPDATES_SEVERAL, fixtures.UPDATES_IN_FLIGHT]),
  ...each(installedAgentSchema, fixtures.AGENTS_EVERY_STATE),
  ...each(agentOverviewSchema, [fixtures.AGENT_OVERVIEW]),
  ...each(registryAgentSchema, fixtures.REGISTRY),
  ...each(accountSchema, fixtures.ACCOUNTS),
  ...each(agentModelsSchema, [fixtures.MODELS]),
  ...each(providerKeySchema, fixtures.KEYS),
  ...each(ceoChoiceSchema, fixtures.CEO_RUNNER_CHOICES),
  ...each(usageReportSchema, [fixtures.USAGE, fixtures.USAGE_EMPTY, fixtures.USAGE_UNSOURCED]),
  ...each(goblinContextSchema, fixtures.CONTEXTS),
  ...each(storageReportSchema, [fixtures.STORAGE]),
  ...each(environmentSchema, [fixtures.ENVIRONMENT_EMPTY, fixtures.ENVIRONMENT_SHARED, fixtures.ENVIRONMENT_ATLAS, fixtures.ENVIRONMENT_WAITING]),
  ...each(connectorSchema, fixtures.CONNECTORS),
  ...each(playbookSchema, fixtures.PLAYBOOKS),
  ...each(projectSchema, fixtures.PROJECTS),
];

test("every gallery fixture satisfies the contract unchanged", () => {
  for (const [schema, fixture] of FIXTURE_CASES) assert.deepEqual(schema.parse(fixture), fixture);
});

test("a key response never carries the key to the screen", async () => {
  const leaked = { provider: "openrouter", provider_name: "OpenRouter", is_set: true, suffix: "alue", used_for: [], secret: "example-value" };
  await withResponses([{ body: { keys: [leaked] } }], async () => {
    const keys = await createSettingsClient("token").keys();
    assert.ok(!JSON.stringify(keys).includes("example-value"));
    assert.equal(keys[0].suffix, "alue");
  });
});

test("a key suffix longer than four characters is refused", async () => {
  const whole = { provider: "openrouter", provider_name: "OpenRouter", is_set: true, suffix: "example-value", used_for: [] };
  await withResponses([{ body: { keys: [whole] } }], async () => {
    await assert.rejects(createSettingsClient("token").keys(), (error: unknown) => error instanceof Error && !error.message.includes("example-value"));
  });
});

test("a secret variable response is stripped of any value", async () => {
  const leaked = { name: "REGISTRY_TOKEN", is_secret: true, value: "example-value", updated_at_ms: 1, agent_ids: [] };
  await withResponses([{ body: { variables: [leaked], requests: [] } }], async () => {
    const environment = await createSettingsClient("token").environment({ kind: "all_projects" });
    assert.deepEqual(environment.variables, [{ name: "REGISTRY_TOKEN", is_secret: true, updated_at_ms: 1, agent_ids: [] }]);
  });
});

test("saving a key sends it in the body only", async () => {
  const saved = { provider: "openrouter", provider_name: "OpenRouter", is_set: true, suffix: "alue", used_for: [] };
  await withResponses([{ body: { key: saved } }], async (calls) => {
    await createSettingsClient("token").saveKey("openrouter", "example-value");
    assert.equal(calls[0].path, "/v2/keys/openrouter");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { secret: "example-value" });
    assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), "token");
  });
});

test("a variable is written under its scope and a secret value stays in the body", async () => {
  const stored = { name: "DATABASE_URL", is_secret: true, updated_at_ms: 1, agent_ids: ["codex"] };
  await withResponses([{ body: { variable: stored } }], async (calls) => {
    const client = createSettingsClient("token");
    const variable = await client.setVariable({ kind: "project", project_id: "shop api" }, "DATABASE_URL", { is_secret: true, value: "example-value", agent_ids: ["codex"] });
    assert.equal(calls[0].path, "/v2/projects/shop%20api/environment/DATABASE_URL");
    assert.ok(!calls[0].path.includes("example-value"));
    assert.deepEqual(variable, stored);
    await client.removeVariable({ kind: "all_projects" }, "LOG_LEVEL");
    assert.equal(calls[1].path, "/v2/environment/LOG_LEVEL/remove");
  });
});

test("an update is applied by kind and id with its operation", async () => {
  await withResponses([{ body: { update: { ...fixtures.AGENT_UPDATE, state: "applying" } } }], async (calls) => {
    const update = await createSettingsClient("token").applyUpdate(fixtures.AGENT_UPDATE, "operation-1");
    assert.equal(calls[0].path, "/v2/updates/agent/codex/apply");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { operation_id: "operation-1" });
    assert.equal(update.state, "applying");
  });
});

test("the agent overview reads the engine's shape and keeps only what the screens use", async () => {
  const failure = { category: "no_answer", message: "no reply to its probe", retry_at_ms: null, at_ms: 5 };
  const engine = {
    agents: [
      { id: "claude-acp", name: "Claude Code", description: "ACP adapter", icon_url: "https://cdn.example/claude.svg", state: "ready", version: "0.115.1", offered_version: "0.116.0", update_available: true, reason: null, sign_in: null, report: { protocol_version: 1 }, probed_at_ms: 4 },
      { id: "pi-acp", name: "Pi", state: "failed", version: "0.0.35", offered_version: null, update_available: false, reason: failure, sign_in: null, report: null, probed_at_ms: null },
    ],
    available: [{ id: "opencode", name: "OpenCode", version: "1.0.3", description: "", distributions: ["npx"], state: "not_installed", installable: true, unavailable_reason: null, reason: null }],
    registry: { source: "starter" },
  };
  await withResponses([{ body: engine }], async (calls) => {
    const overview = await createSettingsClient("token").agents();
    assert.equal(calls[0].path, "/v2/agents");
    assert.deepEqual(overview, {
      agents: [
        { id: "claude-acp", name: "Claude Code", state: "ready", version: "0.115.1", reason: null },
        { id: "pi-acp", name: "Pi", state: "failed", version: "0.0.35", reason: { message: "no reply to its probe" } },
      ],
      available: [{ id: "opencode", name: "OpenCode", version: "1.0.3", state: "not_installed", installable: true, unavailable_reason: null, reason: null }],
    });
  });
});

const ICON_CASES = [
  { name: "an update", path: "/v2/updates", read: (client: ReturnType<typeof createSettingsClient>) => client.updates().then((report) => report.updates), body: (icons: readonly string[]) => ({ ...fixtures.UPDATES_NONE, updates: icons.map((icon_url, index) => ({ ...fixtures.AGENT_UPDATE, id: `agent-${index}`, icon_url })) }) },
  { name: "a registry agent", path: "/v2/acp/registry", read: (client: ReturnType<typeof createSettingsClient>) => client.registryAgents(), body: (icons: readonly string[]) => ({ agents: icons.map((icon_url, index) => ({ ...fixtures.REGISTRY[0], id: `agent-${index}`, icon_url })) }) },
];

for (const { name, path, read, body } of ICON_CASES) {
  test(`${name} with an icon on another site keeps its row and loses only that icon`, async () => {
    await withResponses([{ body: body(["https://cdn.example/lantern.svg", "/v2/icons/quill.svg"]) }], async (calls) => {
      const rows = await read(createSettingsClient("token"));
      assert.equal(calls[0].path, path);
      assert.deepEqual(
        rows.map((row) => [row.id, row.icon_url]),
        [
          ["agent-0", undefined],
          ["agent-1", "/v2/icons/quill.svg"],
        ],
      );
    });
  });
}

test("installing an agent sends its operation once and reads nothing back", async () => {
  await withResponses([{ body: { agent: { id: "opencode", state: "installed" } } }], async (calls) => {
    assert.equal(await createSettingsClient("token").installAgent("opencode", "operation-1"), undefined);
    assert.equal(calls[0].path, "/v2/agents/opencode/install");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { operation_id: "operation-1" });
  });
});

test("an endpoint the engine does not serve yet fails as a 404", async () => {
  await withResponses([{ status: 404, body: { error: "not found" } }], async () => {
    await assert.rejects(createSettingsClient("token").accounts(), (error: unknown) => error instanceof ApiError && error.status === 404);
  });
});

test("the CEO runner is null before setup and reads the bound chat after", async () => {
  await withResponses([{ body: { ceo: null } }], async (calls) => {
    assert.equal(await createSettingsClient("token").ceoRunner(), null);
    assert.equal(calls.length, 1);
  });
  await withResponses([{ body: { ceo: { project_id: "atlas", chat_id: "ceo-1" } } }, { body: { chat: { id: "ceo-1", kind: "codex", model: null } } }], async (calls) => {
    assert.deepEqual(await createSettingsClient("token").ceoRunner(), { chat_id: "ceo-1", harness: "codex", model: null });
    assert.equal(calls[1].path, "/v2/chats/ceo-1");
  });
});

test("the CEO can be set up only on an enabled catalog profile that holds a structured chat", async () => {
  const harness = (id: string, enabled: boolean, capabilities: string[]) => ({ id, label: id.toUpperCase(), vendor: "claude_code", enabled, executable: "claude", protocol: "json_lines", capabilities });
  const harnesses = [harness("chat", true, ["coding", "structured_chat"]), harness("off", false, ["structured_chat"]), harness("terminal", true, ["coding"])];
  await withResponses([{ body: { revision: 1, document: { harnesses, mcp_servers: [] } } }], async (calls) => {
    assert.deepEqual(await createSettingsClient("token").ceoProfiles(), [{ id: "chat", label: "CHAT", vendor: "claude_code", enabled: true, capabilities: ["coding", "structured_chat"] }]);
    assert.equal(calls[0].path, "/v2/catalog");
  });
});

test("connectors come from the catalog with missing fields defaulted", async () => {
  await withResponses([{ body: { revision: 3, document: { mcp_servers: [{ id: "github", label: "GitHub", transport: { kind: "http", url: "https://mcp.example" } }] } } }], async () => {
    assert.deepEqual(await createSettingsClient("token").connectors(), [{ id: "github", label: "GitHub", enabled: false, allowed_tools: [] }]);
  });
});

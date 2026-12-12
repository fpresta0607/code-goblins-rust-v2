import assert from "node:assert/strict";
import test from "node:test";
import type { z } from "zod";
import { ApiError } from "./client.ts";
import * as questFixtures from "./gallery/quest-fixtures.ts";
import * as fixtures from "./gallery/settings-fixtures.ts";
import {
  accountSchema,
  agentModelsSchema,
  agentOverviewSchema,
  archivedPageSchema,
  archivedSchema,
  awayReportSchema,
  awayStatusSchema,
  ceoChoiceSchema,
  connectorSchema,
  createSettingsClient,
  doctorReportSchema,
  environmentSchema,
  gateReceiptSchema,
  goblinContextSchema,
  installedAgentSchema,
  playbookSchema,
  projectRuleSchema,
  projectSchema,
  providerKeySchema,
  questChecksSchema,
  questPlanSchema,
  signInLinkSchema,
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
  ...each(updatesReportSchema, [fixtures.UPDATES_NONE, fixtures.UPDATES_ONE, fixtures.UPDATES_TWO, fixtures.UPDATES_SEVERAL, fixtures.UPDATES_IN_FLIGHT, fixtures.UPDATES_WITH_PROGRAM]),
  ...each(installedAgentSchema, [...fixtures.AGENTS_EVERY_STATE, fixtures.AGENT_SIGNING_IN]),
  ...each(signInLinkSchema, [{ link: { url: fixtures.SIGN_IN_LINK } }]),
  ...each(agentOverviewSchema, [fixtures.AGENT_OVERVIEW]),
  ...each(accountSchema, fixtures.ACCOUNTS),
  ...each(agentModelsSchema, [fixtures.MODELS]),
  ...each(providerKeySchema, fixtures.KEYS),
  ...each(ceoChoiceSchema, fixtures.CEO_RUNNER_CHOICES),
  ...each(usageReportSchema, [fixtures.USAGE, fixtures.USAGE_EMPTY, fixtures.USAGE_UNSOURCED]),
  ...each(goblinContextSchema, [...fixtures.CONTEXTS, fixtures.CONTEXT_AS_REPORTED]),
  ...each(storageReportSchema, [fixtures.STORAGE, fixtures.STORAGE_FILLING]),
  ...each(archivedPageSchema, [fixtures.ARCHIVE_LISTING.chat, fixtures.ARCHIVE_LISTING.turns]),
  ...each(archivedSchema, [fixtures.ARCHIVED_CHAT]),
  ...each(doctorReportSchema, [fixtures.DOCTOR]),
  ...each(environmentSchema, [fixtures.ENVIRONMENT_EMPTY, fixtures.ENVIRONMENT_SHARED, fixtures.ENVIRONMENT_ATLAS, fixtures.ENVIRONMENT_WAITING]),
  ...each(connectorSchema, fixtures.CONNECTORS),
  ...each(playbookSchema, fixtures.PLAYBOOKS),
  ...each(projectSchema, fixtures.PROJECTS),
  ...each(questChecksSchema, [questFixtures.QUEST_CHECKS]),
  ...each(gateReceiptSchema, [questFixtures.GATE_PASSED, questFixtures.GATE_FAILED, questFixtures.GATE_RUNNING]),
  ...each(projectRuleSchema, questFixtures.RULES),
  ...each(questPlanSchema, [questFixtures.QUEST_PLAN]),
];

test("every gallery fixture satisfies the contract unchanged", () => {
  for (const [schema, fixture] of FIXTURE_CASES) assert.deepEqual(schema.parse(fixture), fixture);
});

test("an update row keeps every part the engine names, and a row from an older engine without one still reads", () => {
  for (const part of ["release", "adapter", "program", "packages"] as const) {
    assert.equal(updatesReportSchema.parse({ ...fixtures.UPDATES_NONE, updates: [{ ...fixtures.PROGRAM_UPDATE, part }] }).updates[0].part, part);
  }
  assert.equal(updatesReportSchema.parse(fixtures.UPDATES_TWO).updates[0].part, undefined);
  assert.equal(updatesReportSchema.safeParse({ ...fixtures.UPDATES_NONE, updates: [{ ...fixtures.PROGRAM_UPDATE, part: "plugin" }] }).success, false);
});

test("a key response never carries the key or any part of it to the screen", async () => {
  const leaked = { provider: "openrouter", provider_name: "OpenRouter", is_set: true, suffix: "alue", used_for: [], updated_at_ms: 1, secret: "example-value" };
  await withResponses([{ body: { keys: [leaked] } }], async () => {
    const keys = await createSettingsClient("token").keys();
    assert.ok(!JSON.stringify(keys).includes("alue"));
    assert.deepEqual(keys, [{ provider: "openrouter", provider_name: "OpenRouter", is_set: true, used_for: [], updated_at_ms: 1 }]);
  });
});

test("diagnostics are read from the engine's doctor and keep only what the section shows", async () => {
  const engine = {
    ...fixtures.DOCTOR,
    catalog_revision: 4,
    resources: { ...fixtures.DOCTOR.resources, snapshot: { ...fixtures.DOCTOR.resources.snapshot, disk_path: "/home/owner/.goblins" }, active_jobs: 2 },
    features: { acp_driver: true },
  };
  await withResponses([{ body: engine }], async (calls) => {
    const report = await createSettingsClient("token").doctor();
    assert.equal(calls[0].path, "/v2/doctor");
    assert.equal(calls[0].options.method ?? "GET", "GET");
    assert.deepEqual(report, fixtures.DOCTOR);
  });
});

test("a doctor report with no version is refused", async () => {
  const { version: _version, ...unversioned } = fixtures.DOCTOR;
  await withResponses([{ body: unversioned }], async () => {
    await assert.rejects(createSettingsClient("token").doctor());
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
  const saved = { provider: "openrouter", provider_name: "OpenRouter", is_set: true, used_for: [], updated_at_ms: 1 };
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

test("a backup sends its operation and the path, and the plan is read with or without the engine data", async () => {
  await withResponses([{ body: { ...fixtures.BACKUP_TAKEN, extra: "dropped" } }, { body: fixtures.UNINSTALL_PLAN }, { body: { ...fixtures.UNINSTALL_PLAN, remove_data: true } }], async (calls) => {
    const client = createSettingsClient("token");
    const taken = await client.backUp("backup-1", "/media/disk/goblins-backup");
    assert.equal(calls[0].path, "/v2/storage/backup");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { operation_id: "backup-1", path: "/media/disk/goblins-backup" });
    assert.deepEqual(taken, fixtures.BACKUP_TAKEN);
    await client.uninstallPlan(false);
    assert.equal(calls[1].path, "/v2/storage/uninstall-plan");
    assert.equal((await client.uninstallPlan(true)).remove_data, true);
    assert.equal(calls[2].path, "/v2/storage/uninstall-plan?remove_data=true");
  });
});

test("a plan or backup naming a path that is not a full path is refused", async () => {
  await withResponses([{ body: { ...fixtures.UNINSTALL_PLAN, keeps: [{ path: "relative", why: "kept" }] } }, { body: { ...fixtures.BACKUP_TAKEN, backup: "backup" } }], async () => {
    const client = createSettingsClient("token");
    await assert.rejects(client.uninstallPlan(false));
    await assert.rejects(client.backUp("backup-1", "backup"));
  });
});

test("an archived page is read by kind, the next page by its cursor, and keeps only what the list shows", async () => {
  const engine = { units: [{ kind: "chat", id: "chat-pip", project_id: "atlas", settled_at_ms: 5, month: "2026-11", bytes: 2_048, sha256: "ab".repeat(32) }], next: "[5,\"chat-pip\"]" };
  await withResponses([{ body: engine }], async (calls) => {
    const client = createSettingsClient("token");
    const first = await client.archivedPage("chat", null);
    await client.archivedPage("turns", first.next);
    assert.equal(calls[0].path, "/v2/storage/archive/chat");
    assert.equal(calls[0].options.method ?? "GET", "GET");
    assert.equal(calls[1].path, "/v2/storage/archive/turns?before=%5B5%2C%22chat-pip%22%5D");
    assert.deepEqual(first, { units: [{ kind: "chat", id: "chat-pip", project_id: "atlas", settled_at_ms: 5, month: "2026-11", bytes: 2_048 }], next: "[5,\"chat-pip\"]" });
  });
});

test("an archived chat is read with its messages and never carries its environment to the screen", async () => {
  const unit = { kind: "chat", id: "chat pip", project_id: "atlas", settled_at_ms: 5, month: "2026-11", bytes: 2_048, sha256: "ab".repeat(32) };
  const engine = {
    archived: unit,
    record: { instance_id: "instance-pip", name: "Pip", spec: { title: "Lint", kind: "claude_code", cwd: "/work/atlas", environment: { set: { API_TOKEN: "example-value" } } } },
    chats: ["chat pip"],
    turns: [{ id: "turn-1", session_id: "session-1", state: "completed", text: "Fix the lint", provider_session_id: "p-1", created_at_ms: 1, updated_at_ms: 2 }, null],
    replies: [{ turn_id: "turn-1", messages: ["Looking now.", "Fixed it."], extra: "dropped" }],
  };
  await withResponses([{ body: engine }], async (calls) => {
    const archived = await createSettingsClient("token").archived("chat", "chat pip");
    assert.equal(calls[0].path, "/v2/storage/archive/chat/chat%20pip");
    assert.ok(!JSON.stringify(archived).includes("example-value"));
    assert.deepEqual(archived, {
      archived: { kind: "chat", id: "chat pip", project_id: "atlas", settled_at_ms: 5, month: "2026-11", bytes: 2_048 },
      record: { name: "Pip", spec: { title: "Lint", kind: "claude_code" } },
      turns: [{ id: "turn-1", state: "completed", text: "Fix the lint", created_at_ms: 1, updated_at_ms: 2 }],
      replies: [{ turn_id: "turn-1", messages: ["Looking now.", "Fixed it."] }],
    });
  });
});

test("an archived reply keeps its messages in order and the engine's word on what was cut, and an older engine reads with none", async () => {
  const unit = { kind: "chat", id: "chat-pip", project_id: "atlas", settled_at_ms: 5, month: "2026-11", bytes: 2_048 };
  const cut = "the reply was cut after 65536 bytes; 12 more bytes of it stay in the archive";
  const turns = [{ id: "turn-1", state: "completed", text: "Go" }];
  const replies = [{ turn_id: "turn-1", messages: ["First.", "Second."], cut }, { turn_id: "", messages: [] }, { turn_id: "turn-2", messages: "not a list" }];
  await withResponses([{ body: { archived: unit, record: {}, chats: [], turns, replies } }, { body: { archived: unit, record: {}, chats: [], turns } }], async () => {
    const client = createSettingsClient("token");
    assert.deepEqual((await client.archived("chat", "chat-pip")).replies, [{ turn_id: "turn-1", messages: ["First.", "Second."], cut }]);
    assert.deepEqual((await client.archived("chat", "chat-pip")).replies, []);
  });
});

test("archived CEO turns read back with the chat they came from and a record it does not know is left empty", async () => {
  const unit = { kind: "turns", id: "ceo--turn-000", project_id: "", settled_at_ms: 5, month: "2026-11", bytes: 10, chat_id: "ceo" };
  await withResponses([{ body: { archived: unit, record: { chat_id: "ceo", turn_ids: ["turn-000"] }, chats: ["ceo"], turns: [] } }, { body: { archived: unit, record: null, chats: [], turns: [] } }], async () => {
    const client = createSettingsClient("token");
    assert.deepEqual((await client.archived("turns", "ceo--turn-000")).record, { chat_id: "ceo" });
    assert.deepEqual((await client.archived("turns", "ceo--turn-000")).record, {});
  });
});

test("deleting the archive sends the month and its operation, and an archive kind the list does not show is refused", async () => {
  await withResponses([{ body: { through_month: "2026-10", months: ["2026-09", "2026-10"], units: 4 } }, { body: { units: [{ kind: "task", id: "quest-1", project_id: "atlas", settled_at_ms: 5, month: "2026-11", bytes: 1 }], next: null } }], async (calls) => {
    const client = createSettingsClient("token");
    const deleted = await client.deleteArchive("operation-1", "2026-10");
    assert.equal(calls[0].path, "/v2/storage/archive/delete");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { operation_id: "operation-1", through_month: "2026-10" });
    assert.deepEqual(deleted, { through_month: "2026-10", months: ["2026-09", "2026-10"], units: 4 });
    await assert.rejects(client.archivedPage("chat", null));
  });
});

const PENDING_SIGN_IN = { session_id: "agent-sign-in-7c1e", method_id: "device-login", started_at_ms: 1_765_000_000_000 };

test("the agent overview reads the engine's shape and keeps only what the screens use", async () => {
  const failure = { category: "no_answer", message: "no reply to its probe", retry_at_ms: null, at_ms: 5 };
  const engine = {
    agents: [
      { id: "claude-acp", name: "Claude Code", description: "ACP adapter", icon_url: "https://cdn.example/claude.svg", state: "ready", version: "0.115.1", offered_version: "0.116.0", update_available: true, reason: null, sign_in: null, report: { protocol_version: 1 }, probed_at_ms: 4 },
      { id: "pi-acp", name: "Pi", state: "failed", version: "0.0.35", offered_version: null, update_available: false, reason: failure, sign_in: null, report: null, probed_at_ms: null },
      { id: "codex-acp", name: "Codex", state: "needs_sign_in", version: "0.147.0", offered_version: null, update_available: false, reason: null, sign_in: PENDING_SIGN_IN, report: null, probed_at_ms: 6 },
    ],
    available: [{ id: "opencode", name: "OpenCode", version: "1.0.3", description: "", distributions: ["npx"], state: "not_installed", installable: true, unavailable_reason: null, reason: null }],
    registry: { source: "starter" },
  };
  await withResponses([{ body: engine }], async (calls) => {
    const overview = await createSettingsClient("token").agents();
    assert.equal(calls[0].path, "/v2/agents");
    assert.deepEqual(overview, {
      agents: [
        { id: "claude-acp", name: "Claude Code", state: "ready", version: "0.115.1", reason: null, sign_in: null },
        { id: "pi-acp", name: "Pi", state: "failed", version: "0.0.35", reason: { message: "no reply to its probe" }, sign_in: null },
        { id: "codex-acp", name: "Codex", state: "needs_sign_in", version: "0.147.0", reason: null, sign_in: PENDING_SIGN_IN },
      ],
      available: [{ id: "opencode", name: "OpenCode", version: "1.0.3", state: "not_installed", installable: true, unavailable_reason: null, reason: null }],
    });
  });
});

const ICON_CASES = [
  { name: "an update", path: "/v2/updates", read: (client: ReturnType<typeof createSettingsClient>) => client.updates().then((report) => report.updates), body: (icons: readonly string[]) => ({ ...fixtures.UPDATES_NONE, updates: icons.map((icon_url, index) => ({ ...fixtures.AGENT_UPDATE, id: `agent-${index}`, icon_url })) }) },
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

function engineAgent(state: string, reason: { message: string } | null, signIn: typeof PENDING_SIGN_IN | null = null) {
  const failure = reason && { category: "needs_sign_in", message: reason.message, retry_at_ms: null, at_ms: 5 };
  return { id: "codex-acp", name: "Codex", state, version: "0.147.0", reason: failure, sign_in: signIn, unproven: false, previous_version: null, candidate: null, update: null, updated_at_ms: 5 };
}

const ENGINE_METHODS = [
  { id: "device-login", name: "Device code", description: "Opens a login page", kind: "terminal", arguments: ["login", "--device"], environment_names: [] },
  { id: "api-key", name: "API key", description: null, kind: "agent", arguments: [], environment_names: ["PROVIDER_API_KEY"] },
];
const METHODS = [
  { id: "device-login", name: "Device code", description: "Opens a login page", kind: "terminal" },
  { id: "api-key", name: "API key", description: null, kind: "agent" },
];

const SIGN_IN_REPLIES = [
  {
    outcome: "signed_in",
    engine: { agent: engineAgent("ready", null), sign_in: { outcome: "signed_in", method_id: "api-key", session_id: null }, methods: ENGINE_METHODS },
    read: { agent: { reason: null }, sign_in: { outcome: "signed_in" }, methods: METHODS },
  },
  {
    outcome: "terminal_started",
    engine: { agent: engineAgent("needs_sign_in", null, PENDING_SIGN_IN), sign_in: { outcome: "terminal_started", method_id: "device-login", session_id: PENDING_SIGN_IN.session_id }, methods: ENGINE_METHODS },
    read: { agent: { reason: null }, sign_in: { outcome: "terminal_started", session_id: PENDING_SIGN_IN.session_id }, methods: METHODS },
  },
  {
    outcome: "choose_method",
    engine: { agent: engineAgent("needs_sign_in", null), sign_in: { outcome: "choose_method", method_id: null, session_id: null }, methods: ENGINE_METHODS },
    read: { agent: { reason: null }, sign_in: { outcome: "choose_method" }, methods: METHODS },
  },
  {
    outcome: "not_signed_in",
    engine: { agent: engineAgent("needs_sign_in", { message: "the code expired" }), sign_in: { outcome: "not_signed_in", method_id: "api-key", session_id: null }, methods: ENGINE_METHODS },
    read: { agent: { reason: { message: "the code expired" } }, sign_in: { outcome: "not_signed_in" }, methods: METHODS },
  },
];

for (const { outcome, engine, read } of SIGN_IN_REPLIES) {
  test(`a ${outcome} reply is read as the engine sends it, keeping only what the next step uses`, async () => {
    await withResponses([{ body: engine }], async () => {
      assert.deepEqual(await createSettingsClient("token").signInAgent("codex-acp", "operation-1"), read);
    });
  });
}

const [, TERMINAL_REPLY, CHOOSE_REPLY] = SIGN_IN_REPLIES.map((reply) => reply.engine);
const REFUSED_SIGN_IN_REPLIES: readonly { name: string; reply: unknown }[] = [
  { name: "no outcome", reply: { ...TERMINAL_REPLY, sign_in: { method_id: "device-login", session_id: PENDING_SIGN_IN.session_id } } },
  { name: "an outcome the screen does not know", reply: { ...TERMINAL_REPLY, sign_in: { outcome: "pending", method_id: null, session_id: null } } },
  { name: "a started terminal without its session", reply: { ...TERMINAL_REPLY, sign_in: { outcome: "terminal_started", method_id: "device-login", session_id: null } } },
  { name: "a choice of no methods", reply: { ...CHOOSE_REPLY, methods: [] } },
  { name: "no agent", reply: { sign_in: TERMINAL_REPLY.sign_in, methods: ENGINE_METHODS } },
  { name: "the card the screen once expected", reply: { card_id: "sign-in-codex" } },
];

for (const { name, reply } of REFUSED_SIGN_IN_REPLIES) {
  test(`test_sign_in_refuses_reply_without_outcome: a sign-in reply with ${name} is refused`, async () => {
    await withResponses([{ body: reply }], async () => {
      await assert.rejects(createSettingsClient("token").signInAgent("codex-acp", "operation-1"), /does not understand/);
    });
  });
}

const SIGN_IN_REQUESTS: readonly { name: string; methodId?: string; body: Record<string, string> }[] = [
  { name: "a first press sends its operation and nothing else", body: { operation_id: "operation-1" } },
  { name: "a chosen method is sent beside its operation", methodId: "device-login", body: { operation_id: "operation-1", method_id: "device-login" } },
];

for (const { name, methodId, body } of SIGN_IN_REQUESTS) {
  test(`signing in: ${name}, never an account`, async () => {
    await withResponses([{ body: TERMINAL_REPLY }], async (calls) => {
      await createSettingsClient("token").signInAgent("codex acp", "operation-1", methodId);
      assert.equal(calls[0].path, "/v2/agents/codex%20acp/sign-in");
      assert.equal(calls[0].options.method, "POST");
      assert.deepEqual(JSON.parse(String(calls[0].options.body)), body);
    });
  });
}

test("a sign-in link is read from its own path, and no link reads as none", async () => {
  await withResponses([{ body: { link: { url: "https://login.example.test/device?code=WXYZ", at_ms: 9 } } }, { body: { link: null } }], async (calls) => {
    const client = createSettingsClient("token");
    assert.deepEqual(await client.signInLink("codex-acp"), { url: "https://login.example.test/device?code=WXYZ" });
    assert.equal(await client.signInLink("codex-acp"), null);
    assert.equal(calls[0].path, "/v2/agents/codex-acp/sign-in-link");
  });
});

const WITH_CREDENTIALS = Object.assign(new URL("https://login.example.test/"), { username: "owner", password: "example-value" }).href;

for (const url of ["http://login.example.test/device", "javascript:alert(1)", "file:///etc/passwd", WITH_CREDENTIALS, "login.example.test/device", ""]) {
  test(`a sign-in link to ${JSON.stringify(url)} is refused, never offered`, async () => {
    await withResponses([{ body: { link: { url, at_ms: 9 } } }], async () => {
      await assert.rejects(createSettingsClient("token").signInLink("codex-acp"), (error: unknown) => error instanceof Error && !error.message.includes("example-value"));
    });
  });
}

test("an agent's own status is read for its state and its open login terminal", async () => {
  await withResponses([{ body: { agent: engineAgent("needs_sign_in", null, PENDING_SIGN_IN), installs: [], events: [] } }], async (calls) => {
    assert.deepEqual(await createSettingsClient("token").agentSignInStatus("codex-acp"), { state: "needs_sign_in", sign_in: PENDING_SIGN_IN });
    assert.equal(calls[0].path, "/v2/agents/codex-acp");
  });
});

test("a quest's checks, a gate receipt and a project's rules are read from their own paths", async () => {
  const engineGate = { ...questFixtures.GATE_PASSED, project_id: "task-1", session_id: "gate-session", input: { algorithm: "sha256", digest: "9c1e", paths: 3, bytes: 90 } };
  await withResponses([{ body: questFixtures.QUEST_CHECKS }, { body: { gate: engineGate } }, { body: { rules: questFixtures.RULES } }], async (calls) => {
    const client = createSettingsClient("token");
    assert.deepEqual(await client.questChecks("login fix"), questFixtures.QUEST_CHECKS);
    assert.deepEqual(await client.gateReceipt("task-1", "verify-1"), questFixtures.GATE_PASSED);
    assert.deepEqual(await client.projectRules("atlas"), questFixtures.RULES);
    assert.deepEqual(
      calls.map((call) => call.path),
      ["/v2/tasks/login%20fix/checks", "/v2/projects/task-1/gates/verify-1", "/v2/projects/atlas/rules"],
    );
  });
});

const stagesOf = (stages: unknown) => ({ ...questFixtures.QUEST_CHECKS, stages });
const [PLAN_STAGE, BUILD_STAGE] = questFixtures.QUEST_CHECKS.stages;
const PASSED_CHECK = BUILD_STAGE.checks[0];

test("the quest accepts the extra check that signals an oversized plan and refuses a longer list", () => {
  const checks = Array.from({ length: 33 }, (_, index) => "Check " + index);
  const report = { ...questFixtures.QUEST_CHECKS, acceptance_checks: checks };

  assert.deepEqual(questChecksSchema.parse(report).acceptance_checks, checks);
  assert.equal(questChecksSchema.safeParse({ ...report, acceptance_checks: [...checks, "Excess"] }).success, false);
});

const REFUSED_QUEST_CHECKS: readonly { name: string; report: unknown }[] = [
  { name: "a stage that waits for a stage listed after it", report: stagesOf([{ ...PLAN_STAGE, depends_on: ["build"] }, BUILD_STAGE]) },
  { name: "a stage that waits for a stage the quest does not have", report: stagesOf([PLAN_STAGE, { ...BUILD_STAGE, depends_on: ["design"] }]) },
  { name: "a stage listed twice", report: stagesOf([PLAN_STAGE, { ...PLAN_STAGE, depends_on: ["plan"] }]) },
  { name: "a passed check with no evidence", report: stagesOf([{ ...PLAN_STAGE, checks: [{ ...PASSED_CHECK, evidence: undefined }] }]) },
  { name: "a commit that is not a commit hash", report: stagesOf([{ ...PLAN_STAGE, checks: [{ ...PASSED_CHECK, commit: "main" }] }]) },
  { name: "a check result the screen does not know", report: stagesOf([{ ...PLAN_STAGE, checks: [{ ...PASSED_CHECK, result: "skipped" }] }]) },
  { name: "a checking tier the screen does not know", report: { ...questFixtures.QUEST_CHECKS, tier: "light" } },
  { name: "a stage of a kind the engine does not run", report: stagesOf([{ ...PLAN_STAGE, kind: "deploy" }]) },
  { name: "a stage that does not name its kind", report: stagesOf([{ ...PLAN_STAGE, kind: undefined }]) },
];

for (const { name, report } of REFUSED_QUEST_CHECKS) {
  test(`quest checks with ${name} are refused`, () => {
    assert.equal(questChecksSchema.safeParse(report).success, false);
  });
}

test("the product test, security review and adversarial test stages of a deep or critical quest are read", () => {
  const kinds = ["product_test", "security_review", "adversarial_test"];
  const stages = kinds.map((kind, index) => ({ ...PLAN_STAGE, step_id: kind, kind, depends_on: kinds.slice(0, index).slice(-1) }));
  assert.deepEqual(
    questChecksSchema.parse(stagesOf(stages)).stages.map((stage) => stage.kind),
    kinds,
  );
});

test("quest checks accept up to 48 skipped stages with their reasons", () => {
  const skipped = Array(48).fill({ stage: "review", reason: "Not needed for this tier" });
  const report = { ...questFixtures.QUEST_CHECKS, skipped };

  assert.deepEqual(questChecksSchema.parse(report).skipped, skipped);
  assert.equal(questChecksSchema.safeParse({ ...report, skipped: [...skipped, skipped[0]] }).success, false);
});

test("a product test's attachments reach the screen by name and digest, and a digest that is not one is refused", () => {
  const attachments = Array(8).fill({ name: "fixture output", sha256: "a".repeat(64), is_picture: true });
  const tested = { id: "review:product-test", name: "Product test", result: "passed", ran_by: { kind: "goblin", step_id: "test" }, evidence: { receipt_id: "verify-1", findings: [], attachments } };
  assert.deepEqual(questChecksSchema.parse(stagesOf([{ ...PLAN_STAGE, checks: [tested] }])).stages[0].checks[0], tested);
  const oversized = { ...tested, evidence: { ...tested.evidence, attachments: [...attachments, attachments[0]] } };
  assert.equal(questChecksSchema.safeParse(stagesOf([{ ...PLAN_STAGE, checks: [oversized] }])).success, false);
  const forged = { ...tested, evidence: { ...tested.evidence, attachments: [{ name: "fixture output", sha256: "fixture ok" }] } };
  assert.equal(questChecksSchema.safeParse(stagesOf([{ ...PLAN_STAGE, checks: [forged] }])).success, false);
});

test("a check that has not run carries no commit and no evidence to the screen", () => {
  const notRun = { id: "product-test", name: "Product test", result: "not_run", ran_by: { kind: "engine" }, commit: questFixtures.QUEST_COMMIT, evidence: { receipt_id: "stale", findings: [] } };
  assert.deepEqual(questChecksSchema.parse(stagesOf([{ ...PLAN_STAGE, checks: [notRun] }])).stages[0].checks, [
    { id: "product-test", name: "Product test", result: "not_run", ran_by: { kind: "engine" } },
  ]);
});

test("plan nodes are read from the portfolio with the reason each one waits, and nothing else", async () => {
  const engine = {
    plans: [
      {
        id: "plan-checkout",
        title: "Checkout retry",
        max_active: 1,
        deadline_ms: null,
        total_runs: 1,
        stopped: false,
        finished_at_ms: null,
        runs: [{ number: 1, due_at_ms: 0, completed_at_ms: null, nodes: questFixtures.QUEST_PLAN.runs[0].nodes.map((node) => ({ ...node, priority: 0, depends_on: [], task_state: null })) }],
      },
    ],
  };
  await withResponses([{ body: engine }], async (calls) => {
    assert.deepEqual(await createSettingsClient("token").questPlans(), [questFixtures.QUEST_PLAN]);
    assert.equal(calls[0].path, "/v2/portfolio/plans");
  });
});

test("a plan node in a phase the engine does not write is refused", () => {
  const [node] = questFixtures.QUEST_PLAN.runs[0].nodes;
  assert.equal(questPlanSchema.safeParse({ ...questFixtures.QUEST_PLAN, runs: [{ nodes: [{ ...node, phase: "sleeping" }] }] }).success, false);
});

test("a gate receipt with a status the engine does not write is refused", () => {
  assert.equal(gateReceiptSchema.safeParse({ ...questFixtures.GATE_PASSED, status: "green" }).success, false);
});

test("a rule count below zero is refused", () => {
  assert.equal(projectRuleSchema.safeParse({ ...questFixtures.RULES[0], previous_count: -1 }).success, false);
});

test("a rule with no count before it is read", () => {
  assert.equal(projectRuleSchema.parse({ ...questFixtures.RULES[0], previous_count: null }).previous_count, null);
});

test("a quest stored before tiers existed is read with no tier and the engine's note", () => {
  const report = questChecksSchema.parse({ ...questFixtures.QUEST_CHECKS, tier: null, tier_note: "No checking tier was recorded" });
  assert.equal(report.tier, null);
  assert.equal(report.tier_note, "No checking tier was recorded");
});

test("a failed rule check names the decision the owner would record as its own field", () => {
  const decision = { kind: "rules_file", path: ".goblins/rules.json", sha256: "ab".repeat(32) };
  const withDecision = { ...PASSED_CHECK, result: "failed", evidence: { receipt_id: "verify-1", findings: ["A count was raised"], decisions_needed: [decision] } };
  const [check] = questChecksSchema.parse(stagesOf([{ ...PLAN_STAGE, checks: [withDecision] }])).stages[0].checks;
  assert.deepEqual(check.result === "failed" ? check.evidence.decisions_needed : null, [decision]);
  const shortDigest = { ...withDecision, evidence: { ...withDecision.evidence, decisions_needed: [{ ...decision, sha256: "abc" }] } };
  assert.equal(questChecksSchema.safeParse(stagesOf([{ ...PLAN_STAGE, checks: [shortDigest] }])).success, false);
});

test("a check run on work that is not committed yet is read without a commit", () => {
  const [check] = questChecksSchema.parse(stagesOf([{ ...PLAN_STAGE, checks: [{ ...PASSED_CHECK, commit: undefined }] }])).stages[0].checks;
  assert.equal(check.result === "passed" ? check.commit : "not passed", undefined);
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

test("a project's files are read from its own path as a list of paths", async () => {
  const body = { files: [{ path: "README.md", kind: "file" }, { path: "src/main.rs", kind: "file" }], truncated: false };
  await withResponses([{ body }], async (calls) => {
    assert.deepEqual(await createSettingsClient("token").projectFiles("task 1"), ["README.md", "src/main.rs"]);
    assert.equal(calls[0].path, "/v2/projects/task%201/files");
  });
});

const UNREADABLE_FILE_LISTS: readonly (readonly [string, unknown])[] = [
  ["an entry without a path", { files: [{ kind: "file" }], truncated: false }],
  ["an entry that is not a file", { files: [{ path: "src", kind: "directory" }], truncated: false }],
  ["no files list", { truncated: false }],
];

for (const [name, body] of UNREADABLE_FILE_LISTS) {
  test(`a file list with ${name} is refused`, async () => {
    await withResponses([{ body }], async () => {
      await assert.rejects(createSettingsClient("token").projectFiles("atlas"), /does not understand/);
    });
  });
}

const STRETCH = { id: "away-7f3a", since_ms: 1_000, turned_on_by: { by: "owner_api" } };
const ENDING = { ended_at_ms: 11_801_000, turned_off_by: { by: "owner_api" } };

const AWAY_SWITCHES: readonly (readonly [string, unknown])[] = [
  ["off", { state: "off" }],
  ["on", { state: "on", stretch: STRETCH }],
  ["turning_off", { state: "turning_off", stretch: STRETCH, ending: ENDING }],
  ["unreadable", { state: "unreadable", reason: "its stored record is not a known switch state: EOF" }],
];

for (const [state, engineSwitch] of AWAY_SWITCHES) {
  test(`the Away status reads the ${state} switch and keeps only its state and the last report`, async () => {
    const records = [{ seq: 4, stretch_id: STRETCH.id, request_id: "schema", recorded_at_ms: 2_000, record: { outcome: "decided", question: "Which schema?" } }];
    await withResponses([{ body: { switch: engineSwitch, records, raised_to_ceo: [], last_report: "away-1" } }], async (calls) => {
      assert.deepEqual(await createSettingsClient("token").away(), { switch: { state }, last_report: "away-1" });
      assert.equal(calls[0].path, "/v2/away");
      assert.equal(calls[0].options.method, "GET");
    });
  });
}

test("an Away switch in a state the screen does not know is refused, never read as off", () => {
  assert.equal(awayStatusSchema.safeParse({ switch: { state: "paused" }, last_report: null }).success, false);
  assert.equal(awayStatusSchema.safeParse({ switch: {}, last_report: null }).success, false);
});

for (const [name, path, turn] of [
  ["on", "/v2/away/on", (client: ReturnType<typeof createSettingsClient>) => client.turnAwayOn()],
  ["off", "/v2/away/off", (client: ReturnType<typeof createSettingsClient>) => client.turnAwayOff()],
] as const) {
  test(`turning Away ${name} posts to its own route and reads the switch back`, async () => {
    await withResponses([{ body: { away: name === "on" ? { state: "on", stretch: STRETCH } : { state: "off" } } }], async (calls) => {
      assert.deepEqual(await turn(createSettingsClient("token")), { state: name });
      assert.equal(calls[0].path, path);
      assert.equal(calls[0].options.method, "POST");
      assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), "token");
    });
  });
}

const ENGINE_DECISION = (seq: number, subject: unknown, taskId: string | null) => ({
  seq,
  stretch_id: STRETCH.id,
  request_id: `decision-${seq}`,
  recorded_at_ms: 3_000,
  record: { outcome: "decided", question: "Which schema?", options: ["v1", "v2"], decided: "v2", evidence: "v2 keeps the old readers working.", subject, task_id: taskId },
  change: `/v2/away/decisions/${seq}/change`,
  changed_to: null,
});

const ENGINE_REPORT = {
  stretch: STRETCH,
  ending: ENDING,
  is_reset: false,
  finished: [
    { task_id: "login-fix", title: "Login timeout fix", project_id: "atlas", state: "ready", merge: "merged", goblin: "Pip" },
    { task_id: "export", title: "Export speed", project_id: "atlas", state: "ready", merge: "head_changed", goblin: null },
    { task_id: "old", title: "Old export", project_id: "studio", state: "cancelled", merge: null, goblin: null },
  ],
  decided_for_owner: [ENGINE_DECISION(4, { kind: "choice" }, null)],
  decided_for_goblins: [ENGINE_DECISION(5, { kind: "goblin_question", project_id: "atlas", question_id: "q-1" }, "login-fix")],
  done_through_owner_api: [
    { at_ms: 5_000, kind: "answered_question", project_id: "atlas", question_id: "q-2" },
    { at_ms: 5_100, kind: "resolved_proposal", proposal_id: "retry", decision: "approved" },
    { at_ms: 5_200, kind: "delivery", operation: "merge", project_id: "atlas", operation_id: "merge-1" },
    { at_ms: 5_300, kind: "answered_permission", chat_id: "acp-goblin", turn_id: "turn-3", request_id: "r-9", option_index: 0 },
    { at_ms: 5_400, kind: "decided_connector_call", project_id: "atlas", server_id: "github", operation_id: "o-2", approved: false },
    { at_ms: 5_500, kind: "message_to_ceo", chat_id: "ceo-chat", turn_id: "owner-6", text: "yes" },
  ],
  spent: "Goblins has no figure for what this stretch spent. Goblins never estimates one.",
  needs_owner: [
    { kind: "question", project_id: "atlas", question_id: "q-3", prompt: "Which release first?", waiting_since_ms: 4_000 },
    { kind: "proposal", proposal_id: "export", title: "Export speed", waiting_since_ms: 4_000 },
    { kind: "step", seq: 6, what: "Sign in to the registry", why: "sign_in", card: { project_id: "atlas", question_id: "away-6" } },
    { kind: "landing", task_id: "login-fix", title: "Login timeout fix", project_id: "atlas" },
    { kind: "permission", chat_id: "pip-chat", request_id: "r-1", title: "cargo test", waiting_since_ms: 4_000 },
    { kind: "connector_approval", project_id: "atlas", server_id: "github", operation_id: "o-1", tool: "create_issue", waiting_since_ms: 4_000 },
    { kind: "merge_train", entry_id: "land-export", task_id: "export", project_id: "atlas", title: "Export speed", state: "uncertain", reason: "the merge outcome could not be confirmed" },
  ],
  under_way: [{ task_id: "docs", title: "Docs update", project_id: "studio", state: "implementing", merge: null, goblin: "Moss" }],
  notes: ["1 more of what was done through the owner's API in this stretch is not listed, past the first 500"],
  saved_at_ms: ENDING.ended_at_ms,
};

test("the return report is read by its stretch and keeps every section the screen shows", async () => {
  await withResponses([{ body: { report: ENGINE_REPORT } }], async (calls) => {
    const report = await createSettingsClient("token").awayReport("away-7f3a");
    assert.equal(calls[0].path, "/v2/away/report?stretch_id=away-7f3a");
    assert.deepEqual(report.decided_for_owner, [
      { seq: 4, changed_to: null, record: { outcome: "decided", question: "Which schema?", options: ["v1", "v2"], decided: "v2", evidence: "v2 keeps the old readers working.", subject: { kind: "choice" }, task_id: null } },
    ]);
    assert.deepEqual(
      report.finished.map((task) => [task.task_id, task.merge, task.goblin]),
      [
        ["login-fix", "merged", "Pip"],
        ["export", "head_changed", null],
        ["old", null, null],
      ],
    );
    assert.deepEqual(report.under_way.map((task) => task.goblin), ["Moss"]);
    assert.deepEqual(report.notes, ENGINE_REPORT.notes);
    assert.deepEqual(report.decided_for_goblins.map((decision) => [decision.seq, decision.record.task_id]), [[5, "login-fix"]]);
    assert.deepEqual(report.needs_owner.map((need) => need.kind), ["question", "proposal", "step", "landing", "permission", "connector_approval", "merge_train"]);
    assert.deepEqual(report.done_through_owner_api, [
      { at_ms: 5_000, kind: "answered_question", project_id: "atlas" },
      { at_ms: 5_100, kind: "resolved_proposal", decision: "approved" },
      { at_ms: 5_200, kind: "delivery", operation: "merge", project_id: "atlas" },
      { at_ms: 5_300, kind: "answered_permission", chat_id: "acp-goblin", option_index: 0 },
      { at_ms: 5_400, kind: "decided_connector_call", project_id: "atlas", server_id: "github", approved: false },
      { at_ms: 5_500, kind: "message_to_ceo", chat_id: "ceo-chat", text: "yes" },
    ]);
    assert.equal("spent" in report, false, "the engine reports no figure for what was spent, so none reaches the screen");
  });
});

test("a plan the owner revised while Away reads as its own act and not as an unknown one", () => {
  const revised = { at_ms: 5_050, kind: "revised_proposal", proposal_id: "retry", revision: 2 };

  const report = awayReportSchema.parse({ ...ENGINE_REPORT, done_through_owner_api: [revised] });

  assert.deepEqual(report.done_through_owner_api, [{ at_ms: 5_050, kind: "revised_proposal" }]);
});

test("an act of a kind the screen does not know keeps the report and reads as one unknown act", () => {
  const report = awayReportSchema.parse({ ...ENGINE_REPORT, done_through_owner_api: [{ at_ms: 1, kind: "rotated_key", provider: "lantern" }, ENGINE_REPORT.done_through_owner_api[5]] });
  assert.deepEqual(report.done_through_owner_api, [{ kind: "unknown" }, { at_ms: 5_500, kind: "message_to_ceo", chat_id: "ceo-chat", text: "yes" }]);
});

test("a permission answered with no option and a report from before merges and goblins were reported still read", () => {
  const older = {
    ...ENGINE_REPORT,
    finished: [{ task_id: "login-fix", title: "Login timeout fix", project_id: "atlas", state: "ready" }],
    done_through_owner_api: [{ at_ms: 1, kind: "answered_permission", chat_id: "acp-goblin", turn_id: "turn-3", request_id: "r-9", option_index: null }],
  };
  const report = awayReportSchema.parse(older);
  assert.deepEqual(report.finished.map((task) => [task.merge, task.goblin]), [[undefined, undefined]]);
  assert.deepEqual(report.done_through_owner_api, [{ at_ms: 1, kind: "answered_permission", chat_id: "acp-goblin", option_index: null }]);
});

for (const [name, broken] of [
  ["a decision the CEO left for the owner listed as decided", { ...ENGINE_REPORT, decided_for_owner: [{ ...ENGINE_DECISION(4, { kind: "choice" }, null), record: { outcome: "left_for_owner" } }] }],
  ["something waiting of a kind the screen does not know", { ...ENGINE_REPORT, needs_owner: [{ kind: "invoice", title: "Pay" }] }],
  ["no ending", { ...ENGINE_REPORT, ending: undefined }],
  ["a merge in a state the engine does not write", { ...ENGINE_REPORT, finished: [{ ...ENGINE_REPORT.finished[0], merge: "half" }] }],
  ["a known act missing what it names", { ...ENGINE_REPORT, done_through_owner_api: [{ at_ms: 1, kind: "message_to_ceo", chat_id: "ceo-chat" }] }],
] as const) {
  test(`a return report with ${name} is refused`, () => {
    assert.equal(awayReportSchema.safeParse(broken).success, false);
  });
}

test("a landing the CEO decided while Away is read as a decision for the owner", () => {
  const landing = { ...ENGINE_DECISION(8, { kind: "landing", task_id: "login-fix" }, "login-fix"), record: { ...ENGINE_DECISION(8, null, null).record, options: ["land", "leave it for the owner"], decided: "land", subject: { kind: "landing", task_id: "login-fix" }, task_id: "login-fix" } };
  const report = awayReportSchema.parse({ ...ENGINE_REPORT, decided_for_owner: [landing] });
  assert.deepEqual(
    report.decided_for_owner.map((decision) => [decision.record.subject.kind, decision.record.decided, decision.record.task_id]),
    [["landing", "land", "login-fix"]],
  );
});

test("a decision the engine reports as already changed keeps what it was changed to, and one without the field reads as unchanged", () => {
  const changed = { ...ENGINE_DECISION(4, { kind: "choice" }, null), changed_to: "Use v1 instead" };
  const unchanged = { ...ENGINE_DECISION(5, { kind: "choice" }, null), changed_to: null };
  const fromAnOlderEngine = Object.fromEntries(Object.entries(ENGINE_DECISION(6, { kind: "choice" }, null)).filter(([key]) => key !== "changed_to"));
  const report = awayReportSchema.parse({ ...ENGINE_REPORT, decided_for_owner: [changed, unchanged, fromAnOlderEngine] });
  assert.deepEqual(
    report.decided_for_owner.map((decision) => [decision.seq, decision.changed_to]),
    [
      [4, "Use v1 instead"],
      [5, null],
      [6, undefined],
    ],
  );
  assert.equal(awayReportSchema.safeParse({ ...ENGINE_REPORT, decided_for_owner: [{ ...changed, changed_to: "" }] }).success, false);
});

test("a decision is changed through its own route with the text alone", async () => {
  await withResponses([{ body: { change: { seq: 1, decision_seq: 4, text: "Use v1 instead", changed_at_ms: 9 } } }], async (calls) => {
    assert.deepEqual(await createSettingsClient("token").changeAwayDecision(4, "Use v1 instead"), { decision_seq: 4, text: "Use v1 instead" });
    assert.equal(calls[0].path, "/v2/away/decisions/4/change");
    assert.deepEqual(JSON.parse(String(calls[0].options.body)), { text: "Use v1 instead" });
  });
});

test("a refused switch reaches the screen as a 409 in the engine's words", async () => {
  const words = "Away's switch cannot be read; nothing is decided or landed until the owner resets it";
  await withResponses([{ status: 409, body: { error: words } }], async () => {
    await assert.rejects(createSettingsClient("token").turnAwayOn(), (error: unknown) => error instanceof ApiError && error.status === 409 && error.message === words);
  });
});

test("connectors come from the catalog with missing fields defaulted", async () => {
  await withResponses([{ body: { revision: 3, document: { mcp_servers: [{ id: "github", label: "GitHub", transport: { kind: "http", url: "https://mcp.example" } }] } } }], async () => {
    assert.deepEqual(await createSettingsClient("token").connectors(), [{ id: "github", label: "GitHub", enabled: false, allowed_tools: [] }]);
  });
});

test("agents are read under the names their owner gives them", () => {
  const read = agentOverviewSchema.parse({
    agents: [{ id: "claude-acp", name: "Claude Agent", version: "1", state: "ready", reason: null, sign_in: null }],
    available: [{ id: "pi-acp", name: "pi ACP", version: "1", state: "not_installed", installable: true, unavailable_reason: null, reason: null }],
  });

  assert.deepEqual([...read.agents, ...read.available].map((agent) => agent.name), ["Claude Code", "Pi"]);
});

test("models accept the four startable efforts and refuse a fifth before reading entries", () => {
  const levels = ["low", "medium", "high", "xhigh"];
  const oversized = [...levels, "another"];
  Object.defineProperty(oversized, 0, { get: () => assert.fail("read an oversized effort list") });

  const read = (settable_efforts: string[]) => agentModelsSchema.safeParse({ ...fixtures.MODELS, settable_efforts });

  assert.equal(read(levels).success, true);
  assert.equal(read(oversized).success, false);
});

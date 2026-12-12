import assert from "node:assert/strict";
import test from "node:test";
import { createConnectionsClient } from "./connections-api.ts";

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

const GITHUB = {
  id: "github",
  label: "GitHub",
  enabled: true,
  transport: { kind: "http", url: "https://mcp.example/?key=never-shown" },
  environment_id: null,
  auth_profile_id: "github-login",
  project_roots: [],
  allowed_tools: ["search_issues", "create_issue"],
  approval_required: true,
};
const BROWSER = { id: "browser-tools", label: "Browser tools", transport: { kind: "stdio", executable: "/usr/bin/playwright-mcp", arguments: [] } };
const LOGIN = { id: "github-login", label: "GitHub login", enabled: true, kind: "bearer_token", readiness: "needs_login", credential: { kind: "file", path: "/never/shown" }, project_roots: [] };
const CATALOG = { schema_version: 1, revision: 4, document: { harnesses: [], environments: [], browsers: [], auth_profiles: [LOGIN], mcp_servers: [GITHUB, BROWSER] }, runtime: {} };

test("the catalog gives each connector, with nothing about where it runs beyond its kind", async () => {
  await withResponses([{ body: CATALOG }], async (calls) => {
    const catalog = await createConnectionsClient("token").catalog();
    assert.equal(calls[0].path, "/v2/catalog");
    assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), "token");
    assert.deepEqual(catalog.connectors, [
      { id: "github", label: "GitHub", enabled: true, allowed_tools: ["search_issues", "create_issue"], transport: { kind: "http" }, approval_required: true, auth_profile_id: "github-login" },
      { id: "browser-tools", label: "Browser tools", enabled: false, allowed_tools: [], transport: { kind: "stdio" }, approval_required: true },
    ]);
    assert.deepEqual(catalog.signIns, [{ id: "github-login", label: "GitHub login", readiness: "needs_login" }]);
    assert.ok(!JSON.stringify(catalog).includes("never"));
  });
});

test("connector sign-in requires canonical HTTPS origins and confirmation before a cross-origin link", async () => {
  const origins = { resource_origin: "https://weather.example", issuer_origin: "https://login.example" };
  const link = "https://login.example/authorize";
  for (const body of [{ link }, { ...origins, link }, { ...origins, link: null, issuer_origin: "http://login.example" }, { ...origins, link: null, resource_origin: "https://weather.example/path" }]) {
    await withResponses([{ body }], async () => {
      await assert.rejects(createConnectionsClient("owner").start("weather", "atlas", false));
    });
  }
  await withResponses([{ body: { ...origins, link: null } }, { body: { ...origins, link } }], async (calls) => {
    const client = createConnectionsClient("owner");
    const preview = await client.start("weather", "atlas", false);
    assert.deepEqual(preview, { ...origins, link: null });
    const confirmed = await client.start("weather", "atlas", false, origins);
    assert.deepEqual(confirmed, { ...origins, link });
    assert.deepEqual(JSON.parse(String(calls[1].options.body)).confirm, origins);
  });
});

test("connector sign-in accepts only a public-facing link without token fields", async () => {
  for (const reply of [{ link: "http://login.example" }, { link: "javascript:alert(1)" }, { link: "https://login.example", access_token: crypto.randomUUID() }, { link: "https://login.example/?code_verifier=" + crypto.randomUUID() }]) {
    await withResponses([{ body: { resource_origin: "https://login.example", issuer_origin: "https://login.example", ...reply } }], async () => {
      await assert.rejects(createConnectionsClient("owner").start("weather", "atlas", false));
    });
  }
});

test("a connector with an unknown transport is refused", async () => {
  const unknown = { ...CATALOG, document: { ...CATALOG.document, mcp_servers: [{ ...GITHUB, transport: { kind: "pigeon" } }] } };
  await withResponses([{ body: unknown }], async () => {
    await assert.rejects(createConnectionsClient("token").catalog());
  });
});

const CALL = { operation_id: "op-1", project_id: "atlas", server_id: "github", tool: "search_issues", state: "complete", result: { content: [{ type: "text", text: "<script>x</script>" }] }, error: null, created_at_ms: 5 };

test("past calls are read per project and carry no result", async () => {
  await withResponses([{ body: { operations: [CALL] } }], async (calls) => {
    const history = await createConnectionsClient("token").calls("shop api");
    assert.equal(calls[0].path, "/v2/mcp/operations?project_id=shop%20api");
    assert.deepEqual(history, [{ operation_id: "op-1", project_id: "atlas", server_id: "github", tool: "search_issues", state: "complete", created_at_ms: 5 }]);
  });
});

for (const state of ["awaiting_approval", "pending", "complete", "uncertain", "denied"]) {
  test(`a call that is ${state} is read`, async () => {
    await withResponses([{ body: { operations: [{ ...CALL, state }] } }], async () => {
      const [call] = await createConnectionsClient("token").calls("atlas");
      assert.equal(call.state, state);
    });
  });
}

test("a call in a state this build does not know is refused", async () => {
  await withResponses([{ body: { operations: [{ ...CALL, state: "approved_forever" }] } }], async () => {
    await assert.rejects(createConnectionsClient("token").calls("atlas"));
  });
});

test("a package confirmation carries the exact review and only the owner's tools", async () => {
  const input = { project_id: "atlas", manifest: "{}", allowed_tools: ["read"] };
  const review = {
    revision: 5, project_id: input.project_id,
    connector: {
      version: "2.0.0",
      server: {
        id: "io-example-reader", label: "io.example/reader 2.0.0", enabled: true, approval_required: true, is_registry_import: true,
        project_roots: ["/projects/atlas"], allowed_tools: input.allowed_tools, environment_id: "io-example-reader", auth_profile_id: null,
        transport: { kind: "stdio", executable: "uvx", arguments: [{ kind: "literal", value: "reader==2.0.0" }] },
      },
      environment: {
        id: "io-example-reader", mode: "allowlist", inherit: ["PATH", "HOME"],
        set: { REGION: { kind: "secret", reference: { kind: "environment", name: "MCP_READER_REGION" } } },
      },
    },
  };
  await withResponses([{ body: { review } }, { body: { saved: true } }], async (calls) => {
    const client = createConnectionsClient("token");
    const preview = await client.review(input);
    assert.deepEqual(preview, review);
    assert.equal(calls.length, 1);
    await client.confirm(input, preview);
    assert.deepEqual(calls.map(({ path }) => path), ["/v2/mcp/import", "/v2/mcp/import"]);
    assert.deepEqual(calls.map(({ options }) => JSON.parse(String(options.body))), [input, { ...input, confirm: review }]);
    assert.ok(calls.every(({ options }) => options.redirect === "error"));
  });
});

test("an invalid review cannot be confirmed", async () => {
  await withResponses([{ body: { review: { connector: {} } } }], async (calls) => {
    await assert.rejects(createConnectionsClient("token").review({ project_id: "atlas", manifest: "{}", allowed_tools: [] }));
    assert.equal(calls.length, 1);
  });
});

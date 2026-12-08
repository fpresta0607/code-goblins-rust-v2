// Browser contract test. HTTP/provider output and PTY bytes below are explicit
// fixtures; this validates Home, not a live provider or a real Herdr daemon.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile, mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";

const root = path.resolve(import.meta.dirname, "../dist");
const origin = "http://127.0.0.1:49000";
const output = process.env.GOBLINS_SCREENSHOT_DIR;
const requests = [],
  frames = [],
  errors = [];
const gib = 1024 ** 3;
const projects = [
  { id: "atlas", name: "Atlas", cwd: "/projects/atlas", created_at_ms: 0 },
  { id: "studio", name: "Studio", cwd: "/projects/studio", created_at_ms: 0 },
];
const sessions = ["api-cleanup", "tests-watch"].map((id) => ({
  id,
  cwd: projects[0].cwd,
  core_id: "fixture-core",
  address: `terminal-${id}`,
  launch_state: "running",
  resources: {
    memory_bytes: 2 * gib,
    cpu_slots: 1,
    disk_bytes: 256 * 1024 ** 2,
    max_processes: 512,
    enforcement: "admission_only",
  },
  priority: 0,
  queue_reasons: [],
  terminal: {},
  verification: "not_run",
  reservation_held: true,
  last_error: null,
  unresolved_operations: [],
  created_at_ms: 0,
  updated_at_ms: 0,
}));
sessions.push({
  ...sessions[0],
  id: "docs-update",
  launch_state: "queued",
  core_id: null,
  address: null,
  reservation_held: false,
  queue_reasons: [
    {
      code: "memory_budget",
      message: "Waiting for 2 GiB of available capacity.",
    },
  ],
});
sessions.push({
  ...sessions[0],
  id: "format-check",
  launch_state: "finished",
  reservation_held: false,
  terminal: { exit_code: 0 },
});
const resources = {
  snapshot: {
    measured_at_ms: Date.now(),
    total_memory_bytes: 16 * gib,
    available_memory_bytes: 10 * gib,
    logical_cpus: 8,
    cpu_usage_percent: 12,
    disk_available_bytes: 120 * gib,
    disk_path: "/state",
    measurement_scope: "linux_container",
    notes: [],
  },
  policy: { max_concurrent_jobs: 4 },
  budget: {
    host_memory_reserve_bytes: 4 * gib,
    memory_budget_bytes: 12 * gib,
    memory_reserved_bytes: 4 * gib,
    memory_available_for_jobs_bytes: 8 * gib,
    cpu_slot_budget: 8,
    cpu_slots_reserved: 2,
    disk_reserved_bytes: 512 * 1024 ** 2,
  },
  active_jobs: 2,
  queued_jobs: 1,
  enforcement: {
    available: false,
    backend: null,
    reason: "No delegated hard-limit boundary is available.",
  },
};
const workflows = [
  {
    id: "release-plan",
    title: "Release review",
    state: "waiting_approval",
    verification: "not_run",
    nodes: [
      {
        id: "independent-review",
        depends_on: [],
        session_id: null,
        state: "awaiting_approval",
        exit_code: null,
        last_error: null,
        approval_message: "Continue with the reviewed changes?",
      },
    ],
  },
];
const catalog = {
  schema_version: 1,
  revision: 0,
  document: {
    harnesses: [
      {
        id: "claude-code",
        label: "Claude Code",
        vendor: "claude_code",
        enabled: true,
        executable: "claude",
        arguments: [],
        protocol: "json_lines",
        capabilities: ["coding", "structured_chat", "streaming", "resume"],
        rank: 0,
        project_roots: [],
        mcp_server_ids: [],
        environment_id: "local",
        auth_profile_id: "claude-login",
      },
      {
        id: "codex",
        label: "Codex",
        vendor: "codex",
        enabled: true,
        executable: "codex",
        arguments: [],
        protocol: "json_lines",
        capabilities: ["coding", "structured_chat", "streaming", "resume"],
        rank: 0,
        project_roots: [],
        mcp_server_ids: [],
      },
      {
        id: "acp-fixture",
        label: "Fixture ACP",
        vendor: "custom",
        enabled: false,
        executable: "/fixture/adapter",
        arguments: [],
        protocol: "acp",
        capabilities: ["structured_chat", "streaming"],
        rank: 0,
        project_roots: [],
        mcp_server_ids: [],
      },
    ],
    auth_profiles: [
      {
        id: "claude-login",
        label: "Claude login",
        enabled: true,
        kind: "external_login",
        readiness: "declared_ready",
        project_roots: [],
      },
    ],
    environments: [
      {
        id: "local",
        label: "Local",
        enabled: true,
        backend: "local_herdr",
        mode: "inherit_core",
        inherit: [],
        unset: [],
        set: {},
        project_roots: [],
      },
    ],
    mcp_servers: [
      {
        id: "browser-tools",
        label: "Browser tools",
        enabled: true,
        transport: {
          kind: "stdio",
          executable: "playwright-mcp",
          arguments: [],
        },
        allowed_tools: [
          "browser_snapshot",
          "browser_navigate",
          "browser_take_screenshot",
        ],
        approval_required: true,
        project_roots: [],
      },
    ],
    browsers: [
      {
        id: "local-preview",
        label: "Atlas preview",
        enabled: true,
        kind: "preview",
        url: "http://localhost:3000",
        project_roots: [],
      },
      {
        id: "controlled",
        label: "Controlled browser",
        enabled: true,
        kind: "controlled",
        control_protocol: "mcp",
        mcp_server_id: "browser-tools",
        url: "https://example.org",
        project_roots: [],
      },
    ],
  },
  runtime: {
    harness_drivers: [
      {
        vendor: "claude_code",
        protocol: "json_lines",
        capabilities: ["structured_chat", "streaming", "resume"],
      },
    ],
    mcp_transports: ["stdio"],
    browser_controls: ["mcp"],
  },
};
const tasks = [];
let ceoFixture = null;
const operations = [];
const deliveryRecords = { commit: [], ship: [], merge: [] };
let head = "abc123def456";
const chats = [],
  context = [
    {
      id: "conventions",
      title: "Project conventions",
      body: "Use Rust for the controller. Keep view state separate from job state.",
      updated_at_ms: 1,
    },
  ],
  gates = [],
  approvals = [];
const a2uiPreview = [
  { version: "v0.9.1", createSurface: { surfaceId: "fixture", catalogId: "https://a2ui.org/specification/v0_9_1/catalogs/basic/catalog.json" } },
  { version: "v0.9.1", updateComponents: { surfaceId: "fixture", components: [{ id: "root", component: "Text", text: { path: "/summary" } }] } },
  { version: "v0.9.1", updateDataModel: { surfaceId: "fixture", path: "/summary", value: "A2UI verification details" } },
  { version: "v0.9.1", createSurface: { surfaceId: "quest-fixture", catalogId: "https://codegoblins.local/a2ui/quest/v0_9_1" } },
  { version: "v0.9.1", updateComponents: { surfaceId: "quest-fixture", components: [{id:"root",component:"QuestPanel",title:"Workshop quest",child:"body"},{id:"body",component:"Text",text:"Review the reported test evidence."}] } },
].map(value => JSON.stringify(value)).join("\n");
const question = { id: "release-order", project_id: "atlas", prompt: "Which task should run first?\n\n```goblin-ui\n"+JSON.stringify({version:1,kind:"bar",title:"Decision evidence",unit:"minutes",items:[{label:"Checks",value:2},{label:"Review",value:5}]})+"\n```", choices: ["Run checks", "Review changes"], recommended: 0, answer: null };
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: { width: 1440, height: 1000 } });
page.on("pageerror", (error) => errors.push(error.message));
page.on("dialog", (dialog) => dialog.accept());
await page.routeWebSocket(
  /ws:\/\/127\.0\.0\.1:49000\/v2\/sessions\/[^/]+\/terminal\/ws/,
  (ws) => {
    const id = new URL(ws.url()).pathname.split("/")[3];
    frames.push({ type: "attached", url: ws.url() });
    ws.onMessage((data) => {
      const frame = JSON.parse(String(data));
      frames.push({ id, ...frame });
    });
    ws.send(JSON.stringify({ type: "ready" }));
    ws.send(
      Buffer.from(
        `\x1b[32m${id}\x1b[0m ~/projects/atlas\r\n$ cargo check\r\n    Checking atlas v0.1.0\r\n    Finished dev profile in 0.42s\r\n$ `,
      ),
    );
  },
);
await page.route("http://localhost:3000/**", (route) =>
  route.fulfill({
    contentType: "text/html",
    body: '<html><body style="font:16px system-ui;padding:30px;background:#eff5f1;color:#164633"><h2>Atlas preview</h2><p>Project preview fixture</p></body></html>',
  }),
);
const acpPermission = {
  id: "11111111-1111-4111-8111-111111111111",
  chat_id: "fixture-acp",
  turn_id: "fixture-turn",
  title: "Run scoped tests",
  tool_kind: "execute",
  options: [{index: 0, kind: "allow_once", label: "Run tests"}, {index: 1, kind: "reject_once", label: "Deny"}],
  created_at_ms: Date.now(),
  expires_at_ms: Date.now() + 300000,
};
let permissionChoice;
const sshProfiles = new Map();
await page.route(`${origin}/**`, async (route) => {
  const request = route.request(),
    url = new URL(request.url()),
    method = request.method();
  if (url.pathname.startsWith("/v2/")) {
    assert.equal(request.headers()["x-goblins-token"], "browser-test-token");
    assert.ok(!url.search.includes("token"));
    const body = method === "POST" ? request.postDataJSON() : undefined;
    if (body) requests.push({ path: url.pathname, body });
    let value;
    const parts = url.pathname.split("/");
    if (parts[2] === "projects" && parts[4] === "quick-connect") {
      const project = projects.find(p => p.id === parts[3]);
      assert.ok(project, "Quick Connect must be project scoped");
      if (parts[5] === "workers") {
        assert.equal(method,"GET");
        value={workers:[],transport_available:false};
      } else {
        assert.equal(parts[5],"ssh");
        const hosts=sshProfiles.get(project.id) || [];
        if (parts.length===6 && method==="GET") value={hosts};
        else if(parts.length===6 && method==="POST") {
          assert.deepEqual(Object.keys(body).sort(),["hostname","id","label","port","username"]);
          assert.ok(!hosts.some(h=>h.profile.id===body.id));
          hosts.push({profile:body,enabled:true,attempts:[]});
          sshProfiles.set(project.id,hosts);
          value={hosts};
        } else {
          const host=hosts.find(h=>h.profile.id===parts[6]);
          assert.ok(host);
          assert.equal(method,"POST");
          if(parts[7]==="open") {
            assert.match(body.operation_id,/^ssh-[0-9a-f-]{36}$/);
            assert.equal(host.enabled,true);
            let session=sessions.find(s=>s.id===body.operation_id);
            if(!session) {
              session={...sessions[0],id:body.operation_id,cwd:project.cwd,launch_state:"queued",address:null,reservation_held:false,terminal:null};
              sessions.push(session);
              host.attempts.unshift({id:session.id,state:"queued",session_exists:true});
            }
            value={session};
          } else {
            assert.equal(parts[7],"revoke");
            host.enabled=false;
            value={revoked:true,running_sessions_changed:false};
          }
        }
      }
    }
    else if (url.pathname === "/v2/acp/permissions") value = { permissions: permissionChoice === undefined ? [acpPermission] : [] };
    else if (url.pathname === "/v2/chats/fixture-acp/turns/fixture-turn/permissions/" + acpPermission.id && method === "POST") {
      assert.deepEqual(body, {option_index: 0});
      permissionChoice = body;
      value = {decision: body, provider_execution_confirmed: false};
    }
    else if (url.pathname === "/v2/projects/atlas/speech") {
      assert.equal(method,"GET");
      value={status:{configuration_ready:false,engine:"sherpa-onnx-offline",message:"Local speech model is not configured."},
        entries:[{id:"11111111-1111-4111-8111-111111111111",text:"Check the test suite",created_at_ms:1000}]};
    }
    else if (url.pathname === "/v2/mcp/operations")
      value = {
        operations: operations.filter(
          (operation) =>
            operation.project_id === url.searchParams.get("project_id"),
        ),
      };
    else if (parts[2] === "mcp" && parts[5] === "operations")
      value = {
        operation: operations.find(
          (operation) => operation.operation_id === parts[6],
        ),
      };
    else if (url.pathname === "/v2/tasks" && method === "GET")
      value = { tasks };
    else if (url.pathname === "/v2/tasks" && method === "POST") {
      const task = {
        id: body.id,
        project_id: body.project_id,
        title: body.title,
        state: "preparing",
        worktree: null,
        worktree_project_id: "atlas-worktree",
        steps: [],
        repairs_used: 0,
        repairs_by_signature: {},
        freshness_restarts: 0,
        gate_id: null,
        verified_fingerprint: null,
        plan: null,
        review: null,
        cleanup: "retained",
        last_error: null,
        created_at_ms: 0,
        updated_at_ms: 0,
      };
      tasks.push(task);
      value = { task };
    } else if (parts[2] === "tasks" && parts[4] === "cancel") {
      const task = tasks.find((t) => t.id === parts[3]);
      task.state = "cancelled";
      value = { task };
    } else if (parts[2] === "tasks" && parts[4] === "cleanup") {
      const task = tasks.find((t) => t.id === parts[3]);
      task.cleanup = "removed";
      value = { task };
    } else if (parts[2] === "tasks" && parts[4] === "resume") {
      const task = tasks.find((t) => t.id === parts[3]);
      assert.equal(task.state, "needs_attention");
      task.state = body.instruction ? "repairing" : "verifying";
      if (body.reset_repair_budget)
        task.repair_epoch = (task.repair_epoch || 0) + 1;
      value = { task };
    } else if (url.pathname === "/v2/projects" && method === "GET")
      value = { projects };
    else if (url.pathname === "/v2/projects" && method === "POST") {
      projects.push({ ...body, created_at_ms: 0 });
      value = { project: projects.at(-1) };
    } else if (url.pathname === "/v2/sessions" && method === "GET")
      value = { sessions };
    else if (url.pathname === "/v2/sessions" && method === "POST") {
      const session = {
        ...sessions[0],
        ...body,
        launch_state: "queued",
        address: null,
        reservation_held: false,
      };
      sessions.push(session);
      value = { session };
    } else if (url.pathname === "/v2/resources") value = resources;
    else if (url.pathname === "/v2/workflows" && method === "GET")
      value = { workflows };
    else if (url.pathname === "/v2/workflows" && method === "POST") {
      value = { workflow: { id: body.id, ...body.spec } };
    } else if (url.pathname.endsWith("/approve")) {
      workflows[0].state = "succeeded";
      workflows[0].nodes[0].state = "approved";
      value = { workflow: workflows[0] };
    } else if (url.pathname === "/v2/catalog" && method === "GET")
      value = catalog;
    else if (url.pathname === "/v2/doctor") value = {
      catalog_revision: catalog.revision,
      harnesses: [{
        project_id: "atlas",
        acp_catalog_revision: catalog.revision,
        acp_qualification: "configuration_only",
        acp_profiles: [{
          profile_id: "acp-fixture", label: "Fixture ACP", vendor: "custom", protocol: "acp",
          eligible: false, rank: 0, declared_capabilities: ["structured_chat"],
          effective_capabilities: [],
          reasons: [{code: "disabled", severity: "blocker", message: "Profile is disabled."}],
        }],
        acp_error: null,
      }],
    };
    else if (url.pathname === "/v2/catalog" && method === "POST") {
      assert.equal(body.expected_revision, catalog.revision);
      catalog.document = body.document;
      catalog.revision++;
      value = catalog;
    } else if (url.pathname === "/v2/chats" && method === "GET")
      value = { chats };
    else if (url.pathname === "/v2/chats" && method === "POST") {
      const chat = {
        id: body.id,
        title: body.title,
        kind: "claude_code",
        cwd: projects.find((p) => p.id === body.project_id).cwd,
        model: null,
        created_at_ms: 0,
        updated_at_ms: Date.now(),
        turns: [],
        takeovers: [],
      };
      chats.push(chat);
      value = { chat };
    } else if (parts[2] === "chats" && parts[4] === "queue" && method === "POST") {
      const chat = chats.find(c => c.id === parts[3]);
      chat.message_queue ||= [];
      if (parts.length === 5) {
        const message = {id:body.id,text:body.text,state:"pending",revision:1,priority:0,created_at_ms:0,updated_at_ms:0};
        if (chat.turns.some(t => ["running","queued","cancelling","uncertain"].includes(t.state)) ||
            chat.takeovers.some(t => ["running","queued","cancelling","uncertain"].includes(t.state))) {
          message.blocked_reason = "Waiting for the current invocation to finish.";
          chat.message_queue.push(message);
        } else {
          chat.turns.push({...message,state:"completed",session_id:"api-cleanup",provider_session_id:"fixture-provider-session"});
          message.state = "dispatched";
        }
        value = {message};
      } else {
        const message = chat.message_queue.find(m => m.id === parts[5]);
        assert.equal(body.expected_revision,message.revision);
        message.revision++;
        if (body.action === "edit") message.text = body.text;
        if (body.action === "send_next") message.priority++;
        if (body.action === "cancel") {
          message.state = "cancelled";
          chat.message_queue = chat.message_queue.filter(m => m.id !== message.id);
        }
        value = {message};
      }
    } else if (
      parts[2] === "chats" &&
      parts[4] === "turns" &&
      parts.length === 5 &&
      method === "POST"
    ) {
      const chat = chats.find((c) => c.id === parts[3]);
      const turn = {
        id: body.id,
        text: body.text,
        session_id: "api-cleanup",
        state: "completed",
        provider_session_id: "fixture-provider-session",
        created_at_ms: 0,
        updated_at_ms: 0,
      };
      chat.turns.push(turn);
      value = { turn };
    } else if (parts[2] === "chats" && parts[4] === "takeover") {
      const chat = chats.find((c) => c.id === parts[3]);
      const takeover = {
        operation_id: body.operation_id,
        session_id: "interactive-takeover",
        provider_session_id: "fixture-provider-session",
        state: "running",
        exit_code: null,
        error: null,
        created_at_ms: 0,
        updated_at_ms: 0,
      };
      chat.takeovers.push(takeover);
      sessions.push({
        ...sessions[0],
        id: takeover.session_id,
        unresolved_operations: [],
      });
      value = { takeover };
    } else if (
      parts[2] === "chats" &&
      parts[4] === "takeovers" &&
      parts[6] === "cancel"
    ) {
      const takeover = chats
        .find((chat) => chat.id === parts[3])
        .takeovers.find((item) => item.operation_id === parts[5]);
      takeover.state = "cancelled";
      value = { takeover };
    } else if (parts[2] === "chats" && ["events","agui"].includes(parts.at(-1))) {
      const all = [
        {
          seq: 1,
          turn_id: parts[5],
          kind: "text_delta",
          text: "I checked the project. ",
          data: {},
          created_at_ms: 0,
        },
        {
          seq: 2,
          turn_id: parts[5],
          kind: "tool_end",
          text: "cargo check",
          data: { exit_code: 0 },
          created_at_ms: 0,
        },
        {
          seq: 3,
          turn_id: parts[5],
          kind: "message",
          text: "I checked the project.\n\nThe controller and web workspace are connected.\n\n### Next steps\n\n- Review the pending changes.\n- Run the project's verification command.\n- Create a draft pull request when you're ready.\n\nThe active terminal is available in its own tile.\n\n```goblin-ui\n{\"version\":1,\"kind\":\"metrics\",\"title\":\"Verification summary\",\"items\":[{\"label\":\"Fixture tests\",\"value\":\"203\",\"note\":\"Sample data\"}]}\n```\n\n```goblin-ui\n{\"version\":1,\"kind\":\"choice\",\"title\":\"Choose next step\",\"options\":[\"Inspect the diff\",\"Run checks\"]}\n```" + "\n\n```a2ui\n" + a2uiPreview + "\n```" + "\n\n" + "```goblin-ui\n{\"version\":1,\"kind\":\"bar\",\"title\":\"Verification timings\",\"unit\":\"seconds\",\"items\":[{\"label\":\"Build\",\"value\":8},{\"label\":\"Review\",\"value\":12}]}\n```\n\n```goblin-ui\n{\"version\":1,\"kind\":\"diagram\",\"title\":\"Execution map\",\"nodes\":[{\"id\":\"controller\",\"label\":\"Controller\",\"x\":5,\"y\":40},{\"id\":\"worker\",\"label\":\"Worker\",\"x\":85,\"y\":40}],\"edges\":[{\"from\":\"controller\",\"to\":\"worker\"}]}\n```\n\n```goblin-ui\n{\"version\":1,\"kind\":\"drawing\",\"title\":\"Workflow sketch\",\"strokes\":[{\"tone\":\"accent\",\"points\":[{\"x\":10,\"y\":10},{\"x\":90,\"y\":90}]}]}\n```",
          data: {},
          created_at_ms: 0,
        },
      ];
      if (parts.at(-1)==="agui") {
        const after=Number(url.searchParams.get("journal_after"));
        const frames=[
          {type:"RUN_STARTED",threadId:parts[3],runId:parts[5]},
          {type:"CUSTOM",name:"goblins.journal_ready",value:{version:1,threadId:parts[3],runId:parts[5],after}},
          {type:"CUSTOM",name:"goblins.journal_page",value:{threadId:parts[3],runId:parts[5],rows:all.filter(event=>event.seq>after).slice(0,1)}},
        ].filter(frame=>frame.name!=="goblins.journal_page"||frame.value.rows.length);
        await route.fulfill({contentType:"text/event-stream",body:frames.map(frame=>"data: "+JSON.stringify(frame)+"\n\n").join("")});
        return;
      }
      value = {
        events: all.filter(
          (event) => event.seq > Number(url.searchParams.get("after_seq")),
        ),
      };
    } else if (url.pathname.endsWith("/terminal/ticket"))
      value = {
        ticket: `fixture-ticket-${requests.length}`,
        protocol: "goblins-terminal",
        path: `/v2/sessions/${parts[3]}/terminal/ws`,
        observe: body.observe,
      };
    else if (url.pathname.endsWith("/read"))
      value = {
        text: `Snapshot of ${parts[3]}`,
        complete: true,
        how: "history",
      };
    else if (
      url.pathname.endsWith("/send") ||
      url.pathname.endsWith("/interrupt")
    )
      value = { status: "idle" };
    else if (url.pathname.endsWith("/acknowledge")) {
      sessions.find((s) => s.id === parts[3]).unresolved_operations = [];
      value = { session: sessions.find((s) => s.id === parts[3]) };
    } else if (parts[2] === "projects" && parts[4] === "files")
      value = {
        files: [
          { path: "README.md", kind: "file" },
          { path: "diagram.png", kind: "file" },
          { path: "src/main.rs", kind: "file" },
          { path: "Cargo.toml", kind: "file" },
        ],
        truncated: false,
      };
    else if (parts[2] === "projects" && parts[4] === "image") {
      const bytes = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a8ioAAAAASUVORK5CYII=", "base64");
      await route.fulfill({ status:200, body:bytes, headers: {
        "content-type":"image/png", "x-goblins-sha256":createHash("sha256").update(bytes).digest("hex"),
        "x-goblins-image-width":"1","x-goblins-image-height":"1",
      }});
      return;
    }
    else if (parts[2] === "projects" && parts[4] === "file")
      value = {
        path: url.searchParams.get("path"),
        content: "# Atlas\n\nA local project connected to Goblins.\n",
        sha256: "fixture-sha",
      };
    else if (parts[2] === "projects" && parts[4] === "changes")
      value = {
        head,
        branch: "feature/workspace",
        summary: " M src/main.rs",
        diff: "diff --git a/src/main.rs b/src/main.rs\n@@ -1 +1 @@\n-fn old() {}\n+fn workspace() {}",
        truncated: false,
      };
    else if (
      parts[2] === "projects" &&
      parts[4] === "context" &&
      method === "GET"
    )
      value = { entries: context };
    else if (
      parts[2] === "projects" &&
      parts[4] === "context" &&
      method === "POST"
    ) {
      const existing = context.findIndex((e) => e.id === body.id);
      const entry = { ...body, updated_at_ms: Date.now() };
      if (existing >= 0) context[existing] = entry;
      else context.push(entry);
      value = { entry };
    } else if (
      parts[2] === "projects" &&
      parts[4] === "gates" &&
      method === "GET"
    )
      value = { gates };
    else if (
      parts[2] === "projects" &&
      parts[4] === "gates" &&
      method === "POST"
    ) {
      const gate = {
        id: body.id,
        project_id: parts[3],
        session_id: "format-check",
        status: "passed",
        command: body.argv,
        verified_fingerprint: "fixture-tree",
        head,
        created_at_ms: Date.now(),
        updated_at_ms: Date.now(),
        error: null,
      };
      gates.push(gate);
      value = { gate };
    } else if (
      parts[2] === "projects" &&
      ["commit", "ship", "merge"].includes(parts[4])
    ) {
      const kind = parts[4];
      if (method === "GET") {
        const record = deliveryRecords[kind].find(
          (record) => record.operation_id === parts[5],
        );
        if (!record) {
          await route.fulfill({
            status: 404,
            json: { error: "operation not found" },
          });
          return;
        }
        value = { [kind]: record };
      } else {
        let record;
        if (kind === "commit") {
          head = "committed456789";
          gates.forEach((gate) => {
            gate.status = "stale";
          });
          record = {
            operation_id: body.operation_id,
            project_id: parts[3],
            branch: body.branch,
            state: "committed",
            head,
            fingerprint: body.expected_fingerprint,
            error: null,
            fence: 1,
            created_at_ms: Date.now(),
          };
        } else if (kind === "ship")
          record = {
            operation_id: body.operation_id,
            project_id: parts[3],
            gate_id: body.gate_id,
            head,
            state: "created",
            url: "https://example.org/pull/42",
            error: null,
            created_at_ms: Date.now(),
            fence: 2,
          };
        else
          record = {
            operation_id: body.operation_id,
            project_id: parts[3],
            gate_id: body.gate_id,
            head: body.expected_head,
            state: "merged",
            url: "https://example.org/pull/42",
            auto: body.auto,
            error: null,
            fence: 3,
            created_at_ms: Date.now(),
          };
        deliveryRecords[kind].push(record);
        value = { [kind]: record };
      }
    } else if (parts[2] === "projects" && parts[4] === "task-skills" && method === "GET") {
      assert.ok(projects.some((project) => project.id === parts[3]));
      value = { skills: [
        { name: "project-check", stages: ["plan"], sha256: "a".repeat(64), automatic: true },
        { name: "implementation-hygiene", stages: ["implement", "repair"], sha256: "b".repeat(64), automatic: true },
        { name: "independent-review", stages: ["review"], sha256: "c".repeat(64), automatic: true },
        ...(parts[3] === "atlas" ? [{ name: "atlas-conventions", stages: ["implement"], sha256: "d".repeat(64), automatic: false }] : []),
      ] };
    } else if (url.pathname === "/v2/portfolio/ceo") value = { ceo: ceoFixture };
    else if (url.pathname === "/v2/orchestration/diagnostics") value = { enabled: true, hits: 8, sqlite_reads: 2, redis_errors: 0, rejected_values: 0, busy_fallbacks: 0 };
    else if (url.pathname === "/v2/portfolio/plans") value = { plans: [] };
    else if (url.pathname === "/v2/portfolio/proposals") value = { proposals: [] };
    else if (url.pathname === "/v2/dispatch/quotas") value = { accounts: [] };
    else if (url.pathname === "/v2/mobile/devices") value = { origin: null, devices: [] };
    else if (url.pathname === "/v2/questions") value = { questions: [question] };
    else if (url.pathname === "/v2/projects/atlas/questions/release-order/answer") {
      question.answer = body;
      value = { recorded: true };
    } else if (url.pathname === "/v2/approvals") value = { approvals };
    else if (url.pathname.endsWith("/decide")) {
      const approval = approvals.find((a) => a.operation_id === parts[3]);
      approval.state = "complete";
      value = {
        ...approval,
        state: body.approve ? "complete" : "denied",
        result: {
          content: [{ type: "text", text: "Approved fixture operation" }],
        },
        error: null,
      };
    } else if (parts[2] === "mcp" && parts[5] === "tools" && method === "GET") {
      assert.equal(url.searchParams.get("project_id"), "atlas");
      value = {
        tools: [
          {
            name: "browser_snapshot",
            description: "Read the browser accessibility tree.",
            inputSchema: { type: "object", properties: {} },
          },
        ],
      };
    } else if (
      (parts[2] === "mcp" && method === "POST") ||
      (parts[2] === "browser" && method === "POST")
    ) {
      assert.equal(body.project_id, "atlas");
      const result = {
        operation_id: body.operation_id,
        project_id: body.project_id,
        server_id: "browser-tools",
        tool: parts[2] === "browser" ? `browser_${body.action}` : parts[6],
        state: body.approved ? "complete" : "awaiting_approval",
        result: body.approved
          ? {
              content: [
                {
                  type: "text",
                  text: "# Browser snapshot\nMain: Atlas preview",
                },
              ],
            }
          : null,
        error: null,
      };
      operations.push(result);
      if (!body.approved)
        approvals.push({
          ...result,
          arguments: body.arguments || {},
          created_at_ms: Date.now(),
        });
      value = result;
    } else throw new Error(`Unexpected fixture API: ${method} ${url.pathname}`);
    await route.fulfill({ json: value });
    return;
  }
  const relative = url.pathname === "/" ? "index.html" : url.pathname.slice(1);
  let content = await readFile(path.join(root, relative));
  if (relative === "index.html")
    content = Buffer.from(
      content
        .toString()
        .replace(
          "</head>",
          '<meta name="goblins-instance" content="browser-test-token"></head>',
        ),
    );
  await route.fulfill({
    body: content,
    contentType: relative.endsWith(".html")
      ? "text/html"
      : relative.endsWith(".js")
        ? "text/javascript"
        : relative.endsWith(".css")
          ? "text/css"
          : relative.endsWith(".webp")
            ? "image/webp"
            : relative.endsWith(".png")
              ? "image/png"
              : relative.endsWith(".svg")
                ? "image/svg+xml"
                : relative.endsWith(".woff2")
                  ? "font/woff2"
                  : "text/plain",
  });
});
const shot = async (name) => {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    });
    await page.screenshot({ path: path.join(output, name), fullPage: true });
  }
};
const addTile = async (name, placement = "New tab") => {
  if (placement === "New tab") {
    await page.getByRole("button", { name: "Add tile", exact: true }).click();
  } else {
    await page.getByRole("button", { name: "Workspace layout", exact: true }).click();
    await page.getByRole("menuitem", { name: placement === "Split right" ? "New tile to the right" : "New tile below", exact: true }).click();
  }
  const picker = page.getByRole("region", { name: "Choose a workspace tile", exact: true });
  await picker.waitFor();
  await picker.getByRole("button", { name, exact: true }).click();
  await picker.waitFor({state: "hidden"});
};
try {
  await page.goto(origin);
  await page.getByRole("status").filter({ hasText: "Connected" }).waitFor();
  await page.locator(".chat-welcome .goblin-welcome[data-art-pack=classic]").waitFor();
  assert.equal(await page.locator(".flexlayout__tab_button").count(),1,"fresh workspace starts with only chat");
  assert.equal(await page.getByRole("region",{name:"Board",exact:true}).count(),0);
  assert.equal(await page.getByRole("region",{name:"Terminal",exact:true}).count(),0);
  assert.ok(await page.locator(".app-shell.sidebar-collapsed").count(),"fresh Home has no permanent sidebar");
  await shot("goblins-home-start.png");
  await page.getByRole("button",{name:"Toggle project navigation",exact:true}).click();
  // The V1-inspired candidate tour is a read-only, keyboard-operable dialog.
  const beforeTour = requests.filter(request => request.method === "POST").length;
  const tourButton = page.getByRole("button", {name: "What\u0027s New", exact: true});
  await tourButton.click();
  const tour = page.getByRole("dialog", {name: "What\u0027s new in V2", exact: true});
  await tour.getByText("Build your own workspace", {exact: true}).waitFor();
  await tour.getByText(/not a production release/).waitFor();
  await expect(tour.getByRole("button", {name: "Back", exact: true})).toBeDisabled();
  await shot("goblins-home-whats-new.png");
  await page.keyboard.press("ArrowRight");
  await tour.getByText("Meet the live crew", {exact: true}).waitFor();
  await page.keyboard.press("ArrowLeft");
  await tour.getByText("Build your own workspace", {exact: true}).waitFor();
  await page.keyboard.press("Escape");
  await tour.waitFor({state: "hidden"});
  await expect(tourButton).toBeFocused();
  assert.equal(requests.filter(request => request.method === "POST").length, beforeTour);
  // Help is an in-app guide, not a privileged host lifecycle action.
  const help = page.getByRole("dialog", { name: "Help & setup", exact: true });
  const mutationsBeforeHelp = requests.length;
  await page.getByRole("complementary", { name: "Project navigation" })
    .getByRole("button", { name: "Help & setup", exact: true }).click();
  await help.waitFor();
  await help.getByText("Controller connected.", { exact: true }).waitFor();
  assert.equal(await help.locator(".workshop-quest").count(), 5);
  await help.locator(".quest-ready").getByText("Connect to the engine", { exact: true }).waitFor();
  await help.getByText(/1 enabled login profile/).waitFor();
  await help.getByText(/2 active and 1 queued jobs/).waitFor();
  await help.getByLabel("Execution environment",{exact:true}).selectOption("windows");
  await help.getByText(/Confirm your distribution uses version 2/).waitFor();
  await help.getByRole("combobox",{name:"Setup topic",exact:true}).selectOption("SSH host trust");
  await expect(help.getByRole("textbox",{name:"Guide request",exact:true})).toHaveValue(/ssh host trust for Windows/);
  await help.getByLabel("Execution environment",{exact:true}).selectOption("linux");
  await help.getByText(/Redis is optional/).first().waitFor();
  await expect(help.getByRole("textbox",{name:"Guide request",exact:true})).toHaveValue(/ssh host trust for Linux/);
  await shot("goblins-home-setup.png");
  await page.keyboard.press("Escape");
  await help.waitFor({ state: "hidden" });
  assert.equal(requests.length, mutationsBeforeHelp);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings", exact: true });
  await settings.waitFor();
  await settings.getByText("Redis cache", { exact: true }).waitFor();
  assert.equal(await settings.locator(".workshop-route").count(), 6);
  await settings.getByText("Configured", { exact: true }).waitFor();
  await shot("goblins-home-settings.png");
  await settings.getByLabel("Appearance",{exact:true}).selectOption("minimal");
  assert.equal(await page.locator("html").getAttribute("data-appearance"),"minimal");
  await settings.getByLabel("Appearance",{exact:true}).selectOption("arcade");
  const characterPack=settings.getByLabel("Character pack",{exact:true});
  await expect(characterPack).toHaveValue("classic");
  await characterPack.selectOption("workshop");
  assert.equal(await page.evaluate(()=>localStorage.getItem("goblins.preferences.art-pack.v1")),"workshop");
  await expect(page.locator(".chat-welcome .goblin-welcome")).toHaveAttribute("data-art-pack","workshop");
  await characterPack.selectOption("classic");
  assert.equal(await page.evaluate(()=>localStorage.getItem("goblins.preferences.art-pack.v1")),"classic");
  await expect(page.locator(".chat-welcome .goblin-welcome")).toHaveAttribute("data-art-pack","classic");
  const restore = settings.getByRole("checkbox", { name: /Open CEO conversation on startup/ });
  assert.equal(await restore.isChecked(), true);
  await restore.uncheck();
  assert.equal(await page.evaluate(() => localStorage.getItem("goblins.preferences.ceo-on-start.v1")), "off");
  await restore.check();
  await page.keyboard.press("Escape");
  await settings.waitFor({ state: "hidden" });
  assert.equal(requests.length, mutationsBeforeHelp);

  // The composer menu opens real existing tools; it does not send prompts or
  // imply that local files have been attached to an agent conversation.
  await page.getByRole("button", { name: "Open project tools", exact: true }).click();
  const composerMenu = page.getByRole("menu", { name: "Project tools", exact: true });
  await composerMenu.getByRole("menuitem", { name: "Files", exact: true }).waitFor();
  await composerMenu.getByRole("menuitem", { name: "Connections", exact: true }).waitFor();
  const beforeMenuRequests = requests.filter((request) => request.method === "POST").length;
  await page.keyboard.press("Escape");
  assert.equal(await composerMenu.count(), 0);
  assert.equal(requests.filter((request) => request.method === "POST").length, beforeMenuRequests);
  const beforeSpeech=requests.length;
  await page.getByRole("button",{name:"Speech history",exact:true}).click();
  const speech=page.getByRole("dialog",{name:"Speech history",exact:true});
  await speech.getByText("Check the test suite",{exact:true}).waitFor();
  await speech.getByText("Local speech model is not configured.",{exact:true}).waitFor();
  await shot("goblins-home-speech-history.png");
  await speech.getByRole("button",{name:"Insert",exact:true}).click();
  const draftField = page.getByLabel("Message", {exact:true});
  await expect(draftField).toHaveValue("Check the test suite");
  await expect(draftField).toBeFocused();
  assert.equal(requests.length,beforeSpeech,"history reuse must not send a message");
  await draftField.fill("Keep this draft while browsing files");
  await expect(draftField).toHaveValue("Keep this draft while browsing files");
  await page.getByRole("button", { name: "Open project tools", exact: true }).click();
  await composerMenu.getByRole("menuitem", { name: "Files", exact: true }).click();
  await page.locator(".file-workspace").waitFor();
  assert.equal(await page.getByLabel("Message", { exact: true }).inputValue(), "Keep this draft while browsing files");
  assert.equal(await page.getByLabel("Message", { exact: true }).isVisible(), true);
  assert.equal(requests.filter((request) => request.method === "POST").length, beforeMenuRequests);
  await page.getByRole("button",{name:"diagram.png",exact:true}).click();
  const review = page.getByRole("region",{name:"Image review",exact:true});
  await review.getByRole("img",{name:"diagram.png",exact:true}).waitFor();
  await expect(review.getByRole("img")).toHaveJSProperty("naturalWidth",1);
  await review.getByRole("textbox",{name:"Review note",exact:true}).fill("Make the diagram labels clearer");
  await review.getByRole("button",{name:"Add centered note",exact:true}).click();
  await review.getByRole("button",{name:"Save review to project context",exact:true}).click();
  await review.getByText(/Saved as image-review-/).waitFor();
  const saved = requests.find(r=>r.path==="/v2/projects/atlas/context"&&r.body?.title==="Visual review: diagram.png");
  assert.ok(saved);
  assert.equal(JSON.parse(saved.body.body).marks[0].note,"Make the diagram labels clearer");
  assert.match(JSON.parse(saved.body.body).sha256,/^[a-f0-9]{64}$/);
  await page.getByRole("button", { name: "Open in Review", exact: true }).click();
  const dockedReview = page.getByRole("region", { name: "Review", exact: true });
  await dockedReview.getByRole("img", { name: "diagram.png", exact: true }).waitFor();
  await expect(dockedReview.getByRole("img")).toHaveJSProperty("naturalWidth", 1);
  assert.equal(requests.filter(r => r.path === "/v2/projects/atlas/context" && r.body?.title === "Visual review: diagram.png").length, 1);
  // The workbench is built on demand, not a permanent startup dashboard.
  await addTile("Board");
  await addTile("Terminal","Split below");
  await page.locator(".flexlayout__tab_button").filter({ hasText: "Board" }).first().click();
  await page
    .getByLabel("Message", { exact: true })
    .fill("Review the workspace and suggest the next steps.");
  await page.getByRole("button", { name: "Send message", exact: true }).click();
  await page
    .getByText("The controller and web workspace are connected.", {
      exact: true,
    })
    .waitFor();
  assert.equal(
    await page
      .locator(".markdown")
      .getByText("I checked the project.", { exact: true })
      .count(),
    1,
  );
  await page.getByText("A2UI verification details", { exact: true }).waitFor();
  await page.locator(".goblin-a2ui").getByText("Agent artifact",{exact:true}).first().waitFor();
  const quest = page.getByRole("region",{name:"Workshop quest",exact:true});
  const questTitle = quest.getByRole("heading", { name: "Workshop quest", exact: true });
  await questTitle.waitFor();
  await quest.getByText("Review the reported test evidence.",{exact:true}).waitFor();
  assert.equal(await quest.getByRole("button").count(),0);
  await expect(questTitle).toHaveCSS("font-family", /Pixelify Sans/);
  await expect(questTitle).toHaveCSS("color", "rgb(24, 33, 40)");
  await expect(quest.locator(".goblin-quest-plaque")).toHaveCSS("clip-path", /^polygon/);
  await quest.scrollIntoViewIfNeeded();
  await expect(quest).toBeInViewport({ ratio: 0.95 });
  await shot("goblins-home-a2ui-quest.png");
  const beforeVisualInspection=requests.length;
  const timings=page.getByRole("region",{name:"Verification timings",exact:true});
  const reviewPoint=timings.getByRole("button",{name:"Review: 12 seconds",exact:true});
  await reviewPoint.focus();
  await page.keyboard.press("Enter");
  await expect(reviewPoint).toHaveAttribute("aria-pressed","true");
  await expect(timings.getByRole("status")).toHaveText("Review: 12 seconds");
  const executionMap=page.getByRole("region",{name:"Execution map",exact:true});
  await executionMap.getByRole("button",{name:"Worker",exact:true}).click();
  await expect(executionMap.getByRole("status")).toHaveText("Worker · 1 incoming · 0 outgoing");
  const sketch=page.getByRole("region",{name:"Workflow sketch",exact:true});
  await sketch.getByRole("button",{name:"Zoom drawing",exact:true}).click();
  await expect(sketch.getByRole("region",{name:"Drawing viewport"})).toHaveClass(/is-zoomed/);
  await sketch.getByRole("button",{name:"Reset drawing zoom",exact:true}).click();
  assert.equal(requests.length,beforeVisualInspection,"artifact inspection must not mutate controller state");
  await timings.scrollIntoViewIfNeeded();
  await shot("goblins-home-artifact-inspection.png");
  const widget = page.getByRole("region", { name: "Verification summary", exact: true });
  await widget.getByText("203", { exact: true }).waitFor();
  await widget.getByRole("button", { name: "Schema" }).click();
  await widget.locator("pre").waitFor();
  const choice = page.getByRole("region", { name: "Choose next step", exact: true });
  const beforeChoice = requests.filter(r => r.method === "POST").length;
  await choice.getByRole("button", {name:"Inspect the diff", exact:true}).click();
  assert.equal(await page.getByLabel("Message",{exact:true}).inputValue(),"Inspect the diff");
  assert.equal(requests.filter(r => r.method === "POST").length,beforeChoice);
  await page.getByLabel("Message",{exact:true}).fill("");
  assert.deepEqual(
    requests.find((r) => r.path === "/v2/chats").body.selection,
    { mode: "explicit", profile_id: "claude-code" },
  );
  assert.equal(
    requests.find((r) => r.path === "/v2/chats").body.executable,
    undefined,
  );
  await page
    .getByLabel("Terminal session", { exact: true })
    .selectOption("api-cleanup");
  await page.getByText("Live terminal", { exact: true }).waitFor();
  assert.ok(
    frames.some(
      (frame) => frame.type === "attached" && !frame.url.includes("ticket"),
    ),
  );
  assert.equal(
    requests.find((request) => request.path.endsWith("/terminal/ticket")).body
      .observe,
    false,
  );
  await page.locator(".xterm-helper-textarea").focus();
  await page.keyboard.type("pwd");
  await page.keyboard.press("Enter");
  await page.waitForTimeout(120);
  assert.ok(frames.some((frame) => frame.type === "credit" && frame.bytes > 0));
  assert.ok(
    frames.some((frame) => frame.type === "input" && frame.data.includes("p")),
  );
  await shot("goblins-home-desktop.png");
  const selectedKey = page.locator(".flexlayout__tab_button--selected").first();
  assert.ok(await selectedKey.isVisible());
  const keyStyle = await selectedKey.evaluate(node => {
    const css = getComputedStyle(node);
    return {background:css.backgroundImage,shadow:css.boxShadow,border:css.borderTopLeftRadius};
  });
  assert.equal(keyStyle.background,"none","active dock uses quiet IDE chrome");
  assert.equal(keyStyle.shadow,"none","no raised tab banner");
  assert.equal(keyStyle.border,"5px");
  await shot("goblins-home-quiet-dock.png");
  if (output) {
    const measurements = await page.evaluate(() => {
      const rect = (selector) => {
        const box = (
          typeof selector === "string"
            ? document.querySelector(selector)
            : selector
        )?.getBoundingClientRect();
        if (!box) throw new Error(`Missing measured region: ${selector}`);
        return {
          x: (box.x / innerWidth) * 100,
          y: (box.y / innerHeight) * 100,
          w: (box.width / innerWidth) * 100,
          h: (box.height / innerHeight) * 100,
        };
      };
      return {
        width: innerWidth,
        height: innerHeight,
        chat: rect(".chat-pane"),
        tools: rect('section[aria-label="Board"]'),
        navigation: rect(".recent-chats button"),
        composer: rect(".chat-compose"),
        brand: rect(".brand"),
        new_chat: rect(".sidebar-new-chat"),
        agent: rect(".message-author"),
      };
    });
    await writeFile(
      path.join(output, "desktop-measurements.json"),
      JSON.stringify(measurements, null, 2),
    );
  }
  if (process.env.GOBLINS_CAPTURE_ONLY === "1") {
    await browser.close();
    process.exit(0);
  }

  sessions[0].unresolved_operations = [
    { operation_id: "uncertain-input", kind: "send", state: "uncertain" },
  ];
  await page
    .getByRole("button", { name: "Refresh board", exact: true })
    .click();
  await page.getByText("Observe only", { exact: true }).waitFor();
  const beforeObservedInput = frames.filter(
    (frame) => frame.type === "input",
  ).length;
  await page.locator(".xterm-helper-textarea").focus();
  await page.keyboard.type("must not send");
  assert.equal(
    frames.filter((frame) => frame.type === "input").length,
    beforeObservedInput,
  );
  assert.equal(
    requests
      .filter((request) => request.path.endsWith("/terminal/ticket"))
      .at(-1).body.observe,
    true,
  );
  await page
    .getByRole("button", { name: "Acknowledge after inspection", exact: true })
    .click();
  await page.getByText("Live terminal", { exact: true }).waitFor();

  const board = page.getByRole("region", { name: "Board", exact: true });
  await board.getByRole("button", { name: "New task", exact: true }).click();
  await board.getByText(/A host login alone/).waitFor();
  await board.getByLabel("Task title", { exact: true }).fill("Build settings");
  await board
    .getByLabel("Task instruction", { exact: true })
    .fill("Implement settings with tests and independent review.");
  await board.getByLabel("Task worker").selectOption("claude-code");
  await board.getByLabel("Task reviewer").selectOption("codex");
  await board.getByLabel("Verification program").fill("just");
  await board.getByLabel("Verification arguments, one per line").fill("verify");
  await board.locator("summary").filter({hasText: "Base, models & skills"}).click();
  const mandatory = board.getByRole("checkbox", {name: /project-check/});
  await expect(mandatory).toBeChecked();
  await expect(mandatory).toBeDisabled();
  await board.getByRole("checkbox", {name: /atlas-conventions/}).check();

  await board
    .getByRole("button", { name: "Start development task", exact: true })
    .click();
  await board.getByText("Build settings", { exact: true }).waitFor();
  const submittedTask = requests.find(
    (request) => request.path === "/v2/tasks",
  ).body;
  assert.deepEqual(submittedTask.repair_budget, { per_signature: 3, total: 3 });
  assert.deepEqual(submittedTask.gate.argv, ["just", "verify"]);
  assert.deepEqual(submittedTask.skills, ["atlas-conventions"]);
  assert.deepEqual(submittedTask.reviewer.selection, {
    mode: "explicit",
    profile_id: "codex",
  });
  assert.equal(submittedTask.worker.executable, undefined);
  assert.equal(submittedTask.reviewer.sandbox, undefined);
  await shot("goblins-home-task.png");
  tasks[0].state = "needs_attention";
  await page
    .getByRole("button", { name: "Refresh board", exact: true })
    .click();
  await board.getByText("Resume after inspection", { exact: true }).click();
  await board
    .getByRole("button", { name: "Resume verification", exact: true })
    .click();
  await board.getByText("Verifying", { exact: true }).waitFor();
  assert.deepEqual(
    requests.filter((request) => request.path.endsWith("/resume")).at(-1).body,
    {
      reset_repair_budget: false,
    },
  );
  tasks[0].state = "needs_attention";
  await page
    .getByRole("button", { name: "Refresh board", exact: true })
    .click();
  await board.getByText("Resume after inspection", { exact: true }).click();
  await board
    .getByLabel("Repair instruction (optional)")
    .fill("Handle the new settings validation case.");
  await board
    .getByLabel("Renew the repair budget and retain its history")
    .check();
  await board
    .getByRole("button", { name: "Resume with repair", exact: true })
    .click();
  await board.getByText("Repairing", { exact: true }).waitFor();
  assert.deepEqual(
    requests.filter((request) => request.path.endsWith("/resume")).at(-1).body,
    {
      instruction: "Handle the new settings validation case.",
      reset_repair_budget: true,
    },
  );
  await board.getByRole("button", { name: "Cancel task", exact: true }).click();
  await board
    .getByRole("button", { name: "Clean up worktree", exact: true })
    .click();
  await board.getByText("Worktree removed", { exact: true }).waitFor();

  const beforeResize = await page.evaluate(() =>
    localStorage.getItem("goblins.workspace.layout.v2.atlas"),
  );
  const splitter = page.locator(".flexlayout__splitter").first();
  const splitBox = await splitter.boundingBox();
  assert.ok(splitBox);
  await page.mouse.move(
    splitBox.x + splitBox.width / 2,
    splitBox.y + splitBox.height / 2,
  );
  await page.mouse.down();
  await page.mouse.move(
    splitBox.x + splitBox.width / 2 + 55,
    splitBox.y + splitBox.height / 2,
    { steps: 8 },
  );
  await page.mouse.up();
  assert.notEqual(
    await page.evaluate(() =>
      localStorage.getItem("goblins.workspace.layout.v2.atlas"),
    ),
    beforeResize,
  );

  await addTile("Chat", "Split right");
  const newChat = page.getByRole("region", { name: "New chat", exact: true });
  await newChat
    .getByLabel("Message", { exact: true })
    .fill("A separate conversation draft");
  const chatTabs = page.getByRole("tab", { name: "Chat", exact: true });
  const splitChatId = await chatTabs.last().getAttribute("id");
  assert.ok(splitChatId);
  const splitChatTab = page.locator(`[id="${splitChatId}"]`);
  const splitTabset = page.locator(".flexlayout__tabset").filter({ has: splitChatTab });
  const boardTab = page.getByRole("tab", { name: "Board", exact: true });
  await expect(boardTab).toBeVisible();
  await splitTabset.getByRole("button", { name: "Maximize tabset", exact: true }).click();
  await expect(boardTab).toBeHidden();
  await expect(newChat.getByLabel("Message", { exact: true })).toHaveValue("A separate conversation draft");
  await splitTabset.getByRole("button", { name: "Restore tabset", exact: true }).click();
  await expect(boardTab).toBeVisible();

  const originalTabset = page.locator(".flexlayout__tabset").filter({ has: boardTab });
  await expect(originalTabset.locator(splitChatTab)).toHaveCount(0);
  await boardTab.click();
  const sourceBox = await splitChatTab.boundingBox();
  const destinationBox = await board.boundingBox();
  assert.ok(sourceBox && destinationBox);
  const destinationX = destinationBox.x + destinationBox.width / 2;
  const destinationY = destinationBox.y + destinationBox.height / 2;
  await page.mouse.move(sourceBox.x + sourceBox.width / 2, sourceBox.y + sourceBox.height / 2);
  await page.mouse.down();
  await page.mouse.move(destinationX, destinationY, { steps: 16 });
  await page.mouse.move(destinationX + 2, destinationY);
  await page.mouse.up();
  await expect(originalTabset.locator(splitChatTab)).toHaveCount(1);
  await splitChatTab.click();
  await expect(newChat.getByLabel("Message", { exact: true })).toHaveValue("A separate conversation draft");

  await page.locator(".sidebar-project-settings > summary").click();
  await page.getByRole("button", { name: "Studio", exact: true }).click();
  await page.getByRole("button", { name: "Atlas", exact: true }).click();
  assert.equal(
    await page
      .getByRole("region", { name: "New chat", exact: true })
      .getByLabel("Message", { exact: true })
      .inputValue(),
    "A separate conversation draft",
  );
  const viewCount = await page.locator(".flexlayout__tab_button").count();
  assert.ok(viewCount >= 6);
  await page.reload();
  await page.getByRole("status").filter({ hasText: "Connected" }).waitFor();
  assert.equal(
    await page.locator(".flexlayout__tab_button").count(),
    viewCount,
  );
  assert.equal(requests.filter((r) => r.path.endsWith("/kill")).length, 0);

  await addTile("Context");
  const contextPane = page.getByRole("region", {
    name: "Context",
    exact: true,
  });
  await contextPane.getByLabel("Title", { exact: true }).fill("Release notes");
  await contextPane
    .getByLabel("Context", { exact: true })
    .fill("Use the verification receipt before shipping.");
  await contextPane.getByRole("button", { name: "Save context" }).click();
  await page.getByText("Project context saved.", { exact: true }).waitFor();
  assert.ok(context.some((entry) => entry.title === "Release notes"));
  await addTile("Verification");
  const verify = page.getByRole("region", {
    name: "Verification",
    exact: true,
  });
  await verify.getByLabel("Check program").fill("cargo");
  await verify.getByLabel("Arguments, one per line").fill("test");
  await verify
    .getByRole("button", { name: "Run verification", exact: true })
    .click();
  await verify
    .locator("summary")
    .filter({ hasText: "Commit & merge controls" })
    .click();
  await verify.getByLabel("Branch", { exact: true }).fill("goblins/workspace");
  await verify
    .getByLabel("Commit message", { exact: true })
    .fill("Build the workspace");
  await verify
    .getByRole("button", { name: "Stage and commit", exact: true })
    .click();
  await verify
    .getByRole("button", { name: "Verify committed changes", exact: true })
    .click();
  await verify.locator(".gate-card .status-passed").waitFor();
  assert.equal(
    requests.find((request) => request.path.endsWith("/commit")).body
      .expected_fingerprint,
    "fixture-tree",
  );
  await verify
    .getByRole("button", { name: "Create draft PR", exact: true })
    .click();
  await verify.getByLabel("Title", { exact: true }).fill("Workspace changes");
  await verify
    .getByRole("button", { name: "Push and create draft PR", exact: true })
    .click();
  await verify.getByRole("link", { name: "Open draft pull request" }).waitFor();
  assert.equal(requests.find((r) => r.path.endsWith("/ship")).body.draft, true);
  await verify.getByLabel("Mark the draft PR ready for review").check();
  await verify
    .getByRole("button", { name: "Request merge", exact: true })
    .click();
  await verify.locator(".status-merged").waitFor();
  const mergeRequest = requests.find((request) =>
    request.path.endsWith("/merge"),
  ).body;
  assert.equal(mergeRequest.auto, false);
  assert.equal(mergeRequest.ready, true);
  assert.equal(mergeRequest.expected_head, head);
  const deliveryCount = requests.filter((request) =>
    /\/(commit|ship|merge)$/.test(request.path),
  ).length;

  await addTile("Connections");
  const connections = page.getByRole("region", {
    name: "Connections",
    exact: true,
  });
  await connections.getByText("ACP connection Doctor", {exact:true}).click();
  await connections.getByRole("button", {name:"Check ACP readiness", exact:true}).click();
  await connections.getByText("Configuration blocked", {exact:true}).waitFor();
  await connections.getByText("Profile is disabled.", {exact:true}).waitFor();
  await connections.getByRole("button", {name:"Edit Fixture ACP",exact:true}).click();
  await shot("goblins-home-acp-doctor.png");
  await connections.getByRole("button", { name: "MCP", exact: true }).click();
  await connections
    .getByRole("button", { name: "Browser tools", exact: false })
    .click();
  await connections
    .getByLabel("MCP tool", { exact: true })
    .selectOption("browser_snapshot");
  await connections.getByLabel("Approve this exact tool call").check();
  await connections.getByRole("button", { name: "Run approved tool" }).click();
  await connections.getByText("# Browser snapshot", { exact: false }).waitFor();
  assert.equal(
    requests.find((r) => r.path.includes("/mcp/")).body.project_id,
    "atlas",
  );
  await shot("goblins-home-connections.png");
  const toolPosts = requests.filter((request) =>
    request.path.includes("/mcp/"),
  ).length;
  operations.push({
    operation_id: "unknown-tool",
    project_id: "atlas",
    server_id: "browser-tools",
    tool: "browser_navigate",
    state: "uncertain",
    result: null,
    error: "Connection ended before a result arrived",
  });
  await page.reload();
  const recovered = page.getByRole("region", {
    name: "Connections",
    exact: true,
  });
  await recovered
    .getByText("1 tool operation has an unresolved outcome.", { exact: false })
    .waitFor();
  await recovered
    .locator("summary")
    .filter({ hasText: "Tool history" })
    .click();
  await recovered
    .getByRole("button", { name: "browser_navigate", exact: false })
    .click();
  await recovered
    .getByText("Connection ended before a result arrived", { exact: true })
    .waitFor();
  assert.equal(
    requests.filter((request) => request.path.includes("/mcp/")).length,
    toolPosts,
  );

  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByLabel("Focused workspace pane").waitFor();
  assert.equal(await page.locator(".mobile-pane>.pane").count(), 1);
  const paneOptions = await page
    .getByLabel("Focused workspace pane")
    .locator("option")
    .allTextContents();
  const conversationIndex = paneOptions.findIndex((label) =>
    label.startsWith("Chat · Review"),
  );
  await page
    .getByLabel("Focused workspace pane")
    .selectOption({ index: conversationIndex });
  await page
    .getByText("The controller and web workspace are connected.", {
      exact: true,
    })
    .waitFor();
  await page
    .getByLabel("Message", { exact: true })
    .fill("Mobile draft stays with this chat");
  await page.getByRole("button", { name: "Take over", exact: true }).click();
  await page.getByLabel("Terminal session", { exact: true }).waitFor();
  await expect(page.getByLabel("Terminal session", { exact: true })).toHaveValue("interactive-takeover");
  const takeoverRequest = requests
    .filter((request) => request.path.endsWith("/takeover"))
    .at(-1).body;
  assert.deepEqual(Object.keys(takeoverRequest), ["operation_id"]);
  assert.equal(typeof takeoverRequest.operation_id, "string");
  await page
    .getByLabel("Focused workspace pane")
    .selectOption({ index: conversationIndex });
  await page.getByRole("button", { name: "Stop", exact: true }).click();
  await page.getByRole("button", { name: "Take over", exact: true }).waitFor();
  assert.ok(
    requests.some(
      (request) =>
        request.path.includes("/takeovers/") &&
        request.path.endsWith("/cancel"),
    ),
  );
  chats[0].takeovers[0].state = "uncertain";
  await page
    .getByText("The terminal handoff needs inspection before queued messages can run.", {
      exact: true,
    })
    .waitFor();
  await page.getByRole("button", {name:"Queue message", exact:true}).click();
  const queue = page.getByRole("region",{name:"Queued messages"});
  await queue.getByText("Mobile draft stays with this chat", {exact:true}).waitFor();
  await queue.getByRole("button",{name:"Edit",exact:true}).click();
  await queue.getByRole("textbox",{name:"Edit queued message"}).fill("Updated follow-up");
  await queue.getByRole("button",{name:"Save edit"}).click();
  await queue.getByText("Updated follow-up",{exact:true}).waitFor();
  await queue.getByRole("button",{name:"Send next",exact:true}).click();
  await page.waitForFunction(() => document.querySelector(".message-queue") !== null);
  await queue.getByRole("button",{name:"Cancel message",exact:true}).click();
  await queue.waitFor({state:"hidden"});
  assert.equal(chats[0].turns.length,1);
  await page.getByLabel("Message",{exact:true}).fill("Mobile draft stays with this chat");
  chats[0].takeovers[0].state = "completed";
  await page.getByRole("button", { name: "Take over", exact: true }).waitFor();
  assert.equal(
    await page
      .getByRole("button", { name: "Send message", exact: true })
      .isEnabled(),
    true,
  );
  await shot("goblins-home-mobile.png");
  await addTile("Resources");
  await page.getByRole("region", { name: "Resources", exact: true }).waitFor();
  assert.equal(await page.locator(".mobile-pane>.pane").count(), 1);
  await page
    .getByLabel("Focused workspace pane")
    .selectOption({ index: conversationIndex });
  assert.equal(
    await page.getByLabel("Message", { exact: true }).inputValue(),
    "Mobile draft stays with this chat",
  );
  const kills = requests.filter((r) => r.path.endsWith("/kill")).length;
  await page
    .getByRole("button", { name: "Close focused view", exact: true })
    .click();
  assert.equal(requests.filter((r) => r.path.endsWith("/kill")).length, kills);
  await page.getByRole("button", { name: "Toggle project navigation", exact: true }).click();
  await page.getByRole("button", { name: "New chat", exact: true }).click();
  await page.getByRole("heading", { name: "What are we building?", exact: true }).waitFor();
  assert.equal(await page.getByLabel("Message", { exact: true }).inputValue(), "");
  assert.equal(requests.filter((r) => r.path.endsWith("/kill")).length, kills);
  await shot("goblins-home-mobile-start.png");
  assert.ok(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  );
  assert.equal(
    requests.filter((request) => /\/(commit|ship|merge)$/.test(request.path))
      .length,
    deliveryCount,
  );
  await addTile("Command Center");
  const commandCenter = page.getByRole("region", {name: "Command Center", exact: true});
  await commandCenter.getByRole("radio", { name: "Run checks (recommended)" }).waitFor();
  await commandCenter.getByText("Run scoped tests", {exact:true}).waitFor();
  await shot("goblins-home-permission.png");
  assert.equal(await commandCenter.getByRole("button", {name: /Allow always/}).count(), 0);
  await commandCenter.getByRole("button", {name: "Allow once · Run tests", exact:true}).click();
  await commandCenter.getByRole("heading", {name:"Agent permission request", exact:true}).waitFor({state:"hidden"});
  assert.deepEqual(permissionChoice, {option_index: 0});
  await commandCenter.getByRole("group", { name: "Decision evidence chart", exact: true }).waitFor();
  assert.equal(await commandCenter.getByText("Ready for inspection. Shipping remains explicit.", {exact:true}).count(), 0);
  await commandCenter.getByText("Annotate component", {exact:false}).last().click();
  await commandCenter.getByRole("button", {name:"Annotate Decision evidence / Checks", exact:true}).click();
  await commandCenter.getByRole("textbox",{name:"Component annotation"}).fill("Show the cold-cache benchmark too.");
  await commandCenter.getByRole("button",{name:"Add annotation",exact:true}).click();
  await commandCenter.getByRole("region",{name:"Draft annotations"}).getByText("Show the cold-cache benchmark too.").waitFor();
  await commandCenter.getByRole("button", {name: "Send decision"}).click();
  await commandCenter.getByText("Decision history (1)").click();
  await commandCenter.getByText("Run checks", {exact: true}).waitFor();
  assert.deepEqual(question.answer, {kind: "annotated", decision: {kind:"choice",index:0}, annotations:[{target:"part:1:item:0",label:"Decision evidence / Checks",note:"Show the cold-cache benchmark too."}]});
  await commandCenter.getByRole("region",{name:"Recorded annotations"}).getByText("Show the cold-cache benchmark too.").waitFor();
  const beforeCrew = requests.length;
  await addTile("Crew");
  const crew = page.getByRole("region",{name:"Live crew",exact:true});
  await crew.getByRole("heading",{name:"Your crew",exact:true}).waitFor();
  await crew.getByLabel("Search crew",{exact:true}).fill("unlikely-no-match-123");
  await crew.getByText("No matching conversations.",{exact:true}).waitFor();
  await crew.getByLabel("Search crew",{exact:true}).fill("");
  const rosterEntry = crew.locator(".crew-session-row").first();
  await rosterEntry.waitFor();
  assert.ok(await rosterEntry.getAttribute("data-role"));
  assert.ok(await rosterEntry.getAttribute("data-activity"));
  assert.ok(await rosterEntry.locator(".crew-role-ribbon").innerText());
  const portrait=rosterEntry.locator(".crew-portrait-frame .pixel-goblin");
  await portrait.waitFor();
  assert.equal(await portrait.getAttribute("data-art-pack"),"classic");
  await rosterEntry.locator(".crew-session-title strong").waitFor();
  await rosterEntry.locator(".workshop-metadata").waitFor();
  await rosterEntry.locator(".workshop-provider-mark").waitFor();
  assert.ok(await rosterEntry.getAttribute("aria-describedby"));
  await page.emulateMedia({reducedMotion:"reduce"});
  await expect(rosterEntry).toHaveCSS("transition-duration","0s");
  await page.emulateMedia({reducedMotion:"no-preference"});
  await shot("goblins-home-crew.png");
  assert.equal(requests.length,beforeCrew);
  await page.getByRole("button",{name:"Add tile",exact:true}).click();
  const launcher = page.getByRole("region",{name:"Choose a workspace tile",exact:true});
  await launcher.getByLabel("Search workspace tools").fill("terminal");
  await launcher.getByRole("button",{name:"Terminal",exact:true}).waitFor();
  assert.equal(await launcher.getByRole("button",{name:"Files",exact:true}).count(),0);
  await launcher.getByLabel("Search workspace tools").fill("");
  await shot("goblins-home-launcher.png");
  // Exercise the actual tile picker and shared Terminal navigation at phone width.
  const beforeQuick = requests.length;
  await launcher.getByRole("button",{name:"Quick Connect",exact:true}).click();
  const quick=page.getByRole("region",{name:"Quick Connect",exact:true});
  await quick.getByText("No SSH hosts saved for this project.",{exact:true}).waitFor();
  assert.equal(requests.length,beforeQuick,"opening Quick Connect is read-only");
  await quick.getByLabel("Host name",{exact:true}).fill("Workshop Linux");
  await quick.getByLabel("Hostname or IP",{exact:true}).fill("workshop.example");
  await quick.getByLabel("SSH username",{exact:true}).fill("developer");
  await quick.getByRole("button",{name:"Save SSH host",exact:true}).click();
  const host=quick.locator("article.quick-host").filter({hasText:"Workshop Linux"});
  await host.getByRole("button",{name:"Open Terminal",exact:true}).waitFor();
  await shot("goblins-home-quick-connect.png");
  await host.getByRole("button",{name:"Open Terminal",exact:true}).click();
  const terminal=page.getByRole("region",{name:"Terminal",exact:true});
  await terminal.waitFor();
  const attempt=requests.filter(r=>r.path.includes("/quick-connect/ssh/")&&r.path.endsWith("/open")).at(-1);
  assert.ok(attempt);
  await expect(terminal.getByLabel("Terminal session",{exact:true})).toHaveValue(attempt.body.operation_id);
  await addTile("Quick Connect");
  await quick.getByText("Workshop Linux",{exact:true}).waitFor();
  await quick.getByRole("button",{name:"Inspect terminal",exact:true}).waitFor();
  await quick.getByRole("button",{name:"Code Goblins Host",exact:false}).click();
  await quick.getByText(/Neither is available in this candidate/).waitFor();
  await expect(quick.getByRole("button",{name:"Pair worker (not available)",exact:true})).toBeDisabled();
  // V1 Home crew is a read-only projection. Inspecting a real bound session
  // creates a view, never a second chat, turn, permission or kill operation.
  const beforeHomeCrew=requests.length;
  const fixtureProject=projects.find(p=>p.id==="atlas");
  const ceoChat={id:"home-ceo-fixture",title:"CEO Home fixture",kind:"claude_code",cwd:fixtureProject.cwd,model:null,created_at_ms:1,updated_at_ms:2,turns:[],takeovers:[]};
  const workerChat={...ceoChat,id:"home-worker-fixture",title:"Review scheduler",kind:"codex",updated_at_ms:3,turns:[{id:"home-worker-turn",session_id:"home-worker-session",state:"running",text:"Review scheduler",created_at_ms:1,updated_at_ms:2}]};
  chats.push(ceoChat,workerChat);
  ceoFixture={project_id:"atlas",chat_id:ceoChat.id};
  await page.evaluate(()=>{
    localStorage.removeItem("goblins.workspace.layout.v2.atlas");
    localStorage.setItem("goblins.workspace.project.v2","atlas");
    localStorage.setItem("goblins.preferences.navigation.v1","closed");
    localStorage.setItem("goblins.preferences.ceo-on-start.v1","on");
  });
  // Reload before widening: widening first would mount the old layout's terminals.
  await page.reload();
  await page.setViewportSize({width:1440,height:900});
  await page.locator(".desktop-workspace").waitFor();
  const ceoHome=page.getByRole("region",{name:"Chat: CEO Home fixture",exact:true});
  await ceoHome.getByRole("heading",{name:"What should the Goblins work on today?",exact:true}).waitFor();
  const homeCrew=ceoHome.getByRole("region",{name:"Goblins at work",exact:true});
  const inspectWorker=homeCrew.getByRole("button",{name:"Inspect Review scheduler · Atlas · Working",exact:true});
  await inspectWorker.waitFor();
  await expect(inspectWorker.locator(".pixel-goblin")).toHaveAttribute("data-art-pack","classic");
  await shot("goblins-home-ceo-crew.png");
  await inspectWorker.click();
  const workerPane=page.getByRole("region",{name:"Chat: Review scheduler",exact:true});
  await workerPane.waitFor();
  assert.ok(await ceoHome.isVisible());
  assert.ok(await page.locator(".flexlayout__splitter").count());
  const tabsBeforeRepeat=await page.locator(".flexlayout__tab_button").count();
  await inspectWorker.click();
  assert.equal(await page.locator(".flexlayout__tab_button").count(),tabsBeforeRepeat);
  assert.equal(requests.length,beforeHomeCrew);
  await shot("goblins-home-ceo-inspect.png");
  ceoFixture=null;
  await page.setViewportSize({width:390,height:844});
  // First-run help remains accessible before any project exists, at phone width.
  projects.length = 0;
  await page.reload();
  await page.getByRole("heading", { name: "Open a project", exact: true }).waitFor();
  await page.locator(".first-project").getByRole("button", { name: "Help & setup", exact: true }).click();
  await help.waitFor();
  await help.getByText("Select an existing project on the machine running Goblins.", { exact: true }).waitFor();
  await help.getByRole("button", { name: "Add", exact: true }).click();
  await page.getByRole("dialog", { name: "Add project", exact: true }).waitFor();
  await page.getByRole("button", { name: "Close project form", exact: true }).click();
  assert.deepEqual(errors, []);
  console.log(
    "Home browser check passed: native chat and explicit takeover, authenticated live PTY + credits, tile drag, resize and maximize/restore, independent layouts, bounded task resume, context, fresh verification/commit/ship/merge, durable MCP approval history, mobile focus, and view-close isolation.",
  );
} catch (error) {
  await shot("goblins-home-failure.png");
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}

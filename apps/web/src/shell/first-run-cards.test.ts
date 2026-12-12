import test from "node:test";
import assert from "node:assert/strict";
import { AGENT_SIGNING_IN } from "../gallery/settings-fixtures.ts";
import type { FolderEntry } from "../folders-api.ts";
import type { AgentOverview, AvailableAgent, InstalledAgent } from "../settings-api.ts";
import type { SetupDependency } from "../setup-api.ts";
import { ceoRunners, isCeoRunning, machineLoadable, partsPress, recentRepositories, repositories, setupAgents, setupMachine } from "./first-run-cards.ts";

const installed = (id: string, name: string, state: InstalledAgent["state"] = "ready"): InstalledAgent => ({ id, name, version: "1", state, reason: null, sign_in: null });
const offered = (id: string, name: string, changes: Partial<AvailableAgent> = {}): AvailableAgent => ({
  id,
  name,
  version: "1",
  state: "not_installed",
  installable: true,
  unavailable_reason: null,
  reason: null,
  ...changes,
});
const ids = (rows: readonly { id: string }[]) => rows.map((row) => row.id);

test("the agents card shows Claude Code, Codex and Pi first whatever their state, then the others on the computer by name", () => {
  const rows = setupAgents({
    agents: [installed("zed-agent", "Zed Agent"), installed("codex-acp", "Codex", "needs_sign_in"), installed("amp-acp", "Amp")],
    available: [offered("pi-acp", "Pi"), offered("claude-acp", "Claude Code")],
  });
  assert.deepEqual(
    rows.shown.map((row) => [row.id, row.status]),
    [
      ["claude-acp", "missing"],
      ["codex-acp", "found"],
      ["pi-acp", "missing"],
      ["amp-acp", "signed-in"],
      ["zed-agent", "signed-in"],
    ],
  );
  assert.deepEqual(rows.more, []);
});

test("more agents holds every other agent that can be installed here, by name, with no legacy duplicate", () => {
  const rows = setupAgents({
    agents: [],
    available: [
      offered("opencode-v2", "OpenCode (legacy ID)"),
      offered("opencode", "OpenCode"),
      offered("kimi", "Kimi CLI (Legacy)"),
      offered("kimi-code", "Kimi Code"),
      offered("harn", "Harn (legacy)"),
      offered("goose", "goose", { installable: false, unavailable_reason: "the registry archive is neither a .tar.gz nor a .zip file" }),
      offered("amp-acp", "Amp"),
    ],
  });
  assert.deepEqual(rows.shown, []);
  assert.deepEqual(ids(rows.more), ["amp-acp", "harn", "kimi-code", "opencode"]);
});

test("a main agent that cannot be installed here is shown with no way to install it", () => {
  const rows = setupAgents({ agents: [], available: [offered("claude-acp", "Claude Code", { installable: false, unavailable_reason: "its archive has no published SHA-256" })] });
  assert.deepEqual(rows.shown, [{ id: "claude-acp", name: "Claude Code", harness: "claude-acp", status: "unavailable" }]);
});

test("a failure carries its status and none of the engine's words", () => {
  const rows = setupAgents({
    agents: [{ ...installed("codex-acp", "Codex", "failed"), reason: { message: "no reply to its probe" } }],
    available: [offered("amp-acp", "Amp", { state: "failed", reason: { message: "the registry archive does not match its SHA-256" } })],
  });
  assert.deepEqual(rows.shown, [{ id: "codex-acp", name: "Codex", harness: "codex-acp", status: "failed" }]);
  assert.deepEqual(rows.more, [{ id: "amp-acp", name: "Amp", harness: "amp-acp", status: "install-failed" }]);
});

const INSTALLED_CASES = [
  { state: "ready", status: "signed-in" },
  { state: "needs_sign_in", status: "found" },
  { state: "installed", status: "installed" },
  { state: "failed", status: "failed" },
] as const;

for (const { state, status } of INSTALLED_CASES) {
  test(`an installed agent the engine reports as ${state} is shown as ${status}`, () => {
    assert.equal(setupAgents({ agents: [installed("a", "A", state)], available: [] }).shown[0].status, status);
  });
}

test("an agent whose login terminal is open is shown signing in, not as one to sign in again", () => {
  assert.equal(setupAgents({ agents: [AGENT_SIGNING_IN], available: [] }).shown[0].status, "signing-in");
});

test("an empty report is an empty card", () => {
  assert.deepEqual(setupAgents({ agents: [], available: [] }), { shown: [], more: [] });
});

const DAY = 24 * 60 * 60 * 1000;
const NOW = 100 * DAY;
const folder = (name: string, changedDaysAgo: number | null): FolderEntry => ({ name, path: `/dev/${name}`, shown: name, changed_at_ms: changedDaysAgo === null ? null : NOW - changedDaysAgo * DAY });

test("only repositories are listed, the most recently changed first", () => {
  assert.deepEqual(
    repositories([folder("old", 90), folder("notes", null), folder("new", 1)]).map((entry) => entry.name),
    ["new", "old"],
  );
});

const TICKED_CASES = [
  { name: "those changed in the last month", changed: [1, 29, 31], expected: ["/dev/0", "/dev/1"] },
  { name: "the newest when none changed lately", changed: [40, 90], expected: ["/dev/0"] },
  { name: "nothing when there is no repository", changed: [], expected: [] },
];

for (const { name, changed, expected } of TICKED_CASES) {
  test(`the repositories ticked to begin with are ${name}`, () => {
    assert.deepEqual(recentRepositories(repositories(changed.map((days, index) => folder(String(index), days))), NOW), expected);
  });
}

test("the CEO is offered only the agents the engine reports as ready", () => {
  const overview: AgentOverview = {
    agents: [
      installed("claude-acp", "Claude Code"),
      installed("codex-acp", "Codex", "needs_sign_in"),
      installed("pi-acp", "Pi", "installed"),
      { ...installed("quill", "Quill", "failed"), reason: { message: "no reply" } },
      installed("opencode", "OpenCode"),
    ],
    available: [offered("goose", "Goose")],
  };
  assert.deepEqual(ceoRunners(overview), [
    { id: "claude-acp", name: "Claude Code", harness: "claude-acp" },
    { id: "opencode", name: "OpenCode", harness: "opencode" },
  ]);
});

const turn = { id: "ceo-startup-v1", session_id: "s", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
const RUNNING_CASES = [
  { name: "no CEO recorded", ceo: null, chat: undefined, isRunning: false },
  { name: "a CEO recorded whose conversation has not started", ceo: { project_id: "atlas", chat_id: "ceo" }, chat: { id: "ceo", turns: [] }, isRunning: false },
  { name: "a CEO whose conversation has a turn", ceo: { project_id: "atlas", chat_id: "ceo" }, chat: { id: "ceo", turns: [turn] }, isRunning: true },
] as const;

for (const { name, ceo, chat, isRunning } of RUNNING_CASES) {
  test(`with ${name} the CEO is ${isRunning ? "" : "not "}running`, () => {
    assert.equal(isCeoRunning(ceo, chat), isRunning);
  });
}

const dependency = (id: string, changes: Partial<SetupDependency> = {}): SetupDependency => ({ id, name: id, found: true, version: "1.0.0", detail: null, is_current: null, installed: null, ...changes });
const installStep = { id: "install", title: "Install Bubblewrap and pasta", prepares: ["bubblewrap", "pasta"], needs_administrator: true, by_hand: null };
const herdrStep = { id: "herdr_core", title: "Update Herdr Core", prepares: ["herdr_core"], needs_administrator: false, by_hand: "update Code Goblins" };

test("this computer lists only what is missing or out of date, with one lit block for each program that is ready", () => {
  const view = setupMachine({
    dependencies: [
      dependency("git"),
      dependency("bubblewrap", { found: false, version: null }),
      dependency("herdr_core", { version: "0.1.20", is_current: false }),
      dependency("browser", { found: false, version: null }),
      dependency("node", { is_current: true }),
    ],
    preparation: [installStep, herdrStep],
  });
  assert.deepEqual(
    view.rows.map((row) => [row.id, row.state]),
    [
      ["bubblewrap", "missing"],
      ["herdr_core", "outdated"],
      ["browser", "optional"],
    ],
  );
  assert.deepEqual(view.lit, [true, false, false, true], "a program no step prepares is not counted");
  assert.equal(view.readyCount, 2);
  assert.equal(view.install, installStep);
  assert.deepEqual(view.byHand, [herdrStep]);
  assert.equal(view.isWaiting, true);
});

test("a Herdr Core that did not answer is not ready, and is not out of date either", () => {
  const view = setupMachine({ dependencies: [dependency("git"), dependency("herdr_core", { version: null, is_current: null })], preparation: [] });
  assert.deepEqual(view.rows.map((row) => [row.id, row.state]), [["herdr_core", "silent"]]);
  assert.deepEqual(view.lit, [true, false]);
  assert.equal(view.isWaiting, false);
});

test("a program that prints no version is still ready unless it is Herdr Core", () => {
  const view = setupMachine({ dependencies: [dependency("xvfb", { version: null })], preparation: [] });
  assert.deepEqual(view.rows, []);
  assert.deepEqual(view.lit, [true]);
});

test("a device refused setup reads it as not served; other states pass through", () => {
  assert.deepEqual(machineLoadable({ status: "ready", data: null }), { status: "unavailable" });
  assert.deepEqual(machineLoadable({ status: "loading" }), { status: "loading" });
  assert.deepEqual(machineLoadable({ status: "error", message: "broke" }), { status: "error", message: "broke" });
  const loaded = machineLoadable({ status: "ready", data: { dependencies: [dependency("git")], preparation: [] } });
  assert.equal(loaded.status === "ready" && loaded.data.readyCount, 1);
});

test("this computer waits for nobody when the engine plans no step, even with an optional program missing", () => {
  const view = setupMachine({ dependencies: [dependency("git"), dependency("browser", { found: false, version: null })], preparation: [] });
  assert.equal(view.isWaiting, false);
  assert.equal(view.install, null);
  assert.deepEqual(view.byHand, []);
  assert.deepEqual(view.rows.map((row) => [row.id, row.state]), [["browser", "optional"]]);
  assert.deepEqual(view.lit, [true]);
});

test("a step that only says how to do it by hand offers no install press", () => {
  const byHand = { ...installStep, id: "by_hand", prepares: ["uv"], by_hand: "Install Homebrew from brew.sh" };
  const view = setupMachine({ dependencies: [dependency("uv", { found: false, version: null })], preparation: [byHand] });
  assert.equal(view.install, null);
  assert.deepEqual(view.byHand, [byHand]);
  assert.equal(view.isWaiting, true);
});

const partsStep = { id: "parts", title: "Update Herdr Core", prepares: ["herdr_core"], needs_administrator: false, by_hand: null };

test("an out-of-date Herdr Core with a pinned download is one press of its own, not a step by hand", () => {
  const view = setupMachine({ dependencies: [dependency("git"), dependency("herdr_core", { version: "0.1.20", is_current: false })], preparation: [partsStep] });
  assert.equal(view.parts, partsStep);
  assert.equal(view.install, null);
  assert.deepEqual(view.byHand, []);
  assert.equal(view.isWaiting, true);
  assert.deepEqual(view.rows.map((row) => [row.id, row.state]), [["herdr_core", "outdated"]]);
  assert.equal(partsPress(partsStep), "Update");
  assert.equal(partsPress({ ...partsStep, title: "Install Herdr Core and the browser" }), "Download");
});

test("a part installed and waiting for the app to open again is a step by hand and still not ready", () => {
  const openAgain = { id: "open_again", title: "Open Code Goblins again", prepares: ["herdr_core"], needs_administrator: false, by_hand: "close Code Goblins and open it again" };
  const view = setupMachine({ dependencies: [dependency("herdr_core", { version: "0.1.20", is_current: false, installed: "0.1.23" })], preparation: [openAgain] });
  assert.equal(view.parts, null);
  assert.deepEqual(view.byHand, [openAgain]);
  assert.deepEqual(view.lit, [false]);
});

test("an optional program says what is missing, and a counted one keeps only its state", () => {
  const said = "Browser previews are unavailable on this computer";
  const view = setupMachine({
    dependencies: [dependency("browser", { found: false, version: null, detail: said }), dependency("pasta", { found: false, version: null, detail: "pasta was not found" })],
    preparation: [{ ...installStep, prepares: ["pasta"] }],
  });
  assert.deepEqual(
    view.rows.map((row) => [row.id, row.detail]),
    [
      ["pasta", null],
      ["browser", said],
    ],
  );
});

test("the browser row keeps the engine's install result and shares the download with Herdr Core", () => {
  const step = { ...partsStep, title: "Install Herdr Core and the browser", prepares: ["herdr_core", "browser"] };
  const detail = "The browser digest does not match the pinned release";
  const view = setupMachine({
    dependencies: [dependency("herdr_core", { is_current: false }), dependency("browser", { found: false, version: null, detail })],
    preparation: [step],
  });

  assert.equal(view.parts, step);
  assert.equal(view.install, null);
  assert.deepEqual(view.lit, [false, false]);
  assert.equal(view.rows[1].detail, detail);
});

test("a verified browser shows its version and needs no restart", () => {
  const browser = dependency("browser", { is_current: true, installed: "1.0.0", detail: "The pinned browser and its sandbox are ready" });
  const view = setupMachine({ dependencies: [browser], preparation: [] });

  assert.deepEqual(view.rows.map((row) => [row.state, row.version]), [["ready", "1.0.0"]]);
  assert.equal(view.readyCount, 1);
  assert.equal(view.isWaiting, false);
  assert.equal(view.parts, null);
});

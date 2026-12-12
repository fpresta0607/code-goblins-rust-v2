import assert from "node:assert/strict";
import test from "node:test";
import type { ConnectorCall, ConnectorDetail, ConnectorSignIn } from "../connections-api.ts";
import { connectorViews } from "./connections-model.ts";

const NOW = 10 * 60 * 60_000;
const PROJECTS = [
  { id: "atlas", name: "Atlas" },
  { id: "studio", name: "Studio" },
];

const connector = (id: string, parts: Partial<ConnectorDetail> = {}): ConnectorDetail => ({
  id,
  label: id,
  enabled: true,
  allowed_tools: ["search_issues"],
  transport: { kind: "stdio" },
  approval_required: true,
  ...parts,
});

const call = (operationId: string, parts: Partial<ConnectorCall> = {}): ConnectorCall => ({
  operation_id: operationId,
  project_id: "atlas",
  server_id: "github",
  tool: "search_issues",
  state: "complete",
  created_at_ms: NOW,
  ...parts,
});

const viewOf = (connectors: readonly ConnectorDetail[], calls: readonly ConnectorCall[] = [], signIns: readonly ConnectorSignIn[] = []) => connectorViews(connectors, signIns, calls, PROJECTS, NOW);

test("each connector keeps the catalog's order, its name and its allowlisted tools in words", () => {
  const views = viewOf([connector("github", { label: "GitHub", allowed_tools: ["search_issues", "createIssue"] }), connector("sentry", { label: "Sentry", allowed_tools: [] })]);
  assert.deepEqual(
    views.map(({ id, name, toolCount, tools }) => ({ id, name, toolCount, tools })),
    [
      { id: "github", name: "GitHub", toolCount: 2, tools: ["Search issues", "Create issue"] },
      { id: "sentry", name: "Sentry", toolCount: 0, tools: [] },
    ],
  );
});

const STATES: readonly (readonly [string, Partial<ConnectorDetail>, readonly ConnectorCall[], string])[] = [
  ["an enabled connector", {}, [], "on"],
  ["a turned off connector", { enabled: false }, [], "off"],
  ["a connector with a call waiting for approval", {}, [call("op-1", { state: "awaiting_approval" })], "waiting"],
  ["a turned off connector with a call waiting", { enabled: false }, [call("op-1", { state: "awaiting_approval" })], "off"],
  ["a connector whose waiting call belongs to another", {}, [call("op-1", { state: "awaiting_approval", server_id: "sentry" })], "on"],
];

for (const [name, parts, calls, state] of STATES) {
  test(`${name} is ${state}`, () => {
    assert.equal(viewOf([connector("github", parts)], calls)[0].state, state);
  });
}

test("a connector counts its own calls that wait for the owner", () => {
  const views = viewOf(
    [connector("github"), connector("sentry")],
    [call("op-1", { state: "awaiting_approval" }), call("op-2", { state: "awaiting_approval", project_id: "studio" }), call("op-3"), call("op-4", { state: "awaiting_approval", server_id: "sentry" })],
  );
  assert.deepEqual(
    views.map((view) => view.waitingCount),
    [2, 1],
  );
});

const LOGIN = (readiness: ConnectorSignIn["readiness"]): ConnectorSignIn[] => [{ id: "login", label: "Login", readiness }];
const FACTS: readonly (readonly [string, Partial<ConnectorDetail>, readonly ConnectorSignIn[], readonly (readonly [string, string | undefined])[]])[] = [
  ["a local connector that asks first", {}, [], [["Runs on your computer", undefined], ["Asks you before each call", undefined]]],
  ["a remote connector that runs without asking", { transport: { kind: "http" }, approval_required: false }, [], [["Runs on a remote server", undefined], ["Runs its tools without asking", undefined]]],
  ["a connector whose sign-in needs the owner", { auth_profile_id: "login" }, LOGIN("needs_login"), [["Profile needs sign-in", "waiting"], ["Runs on your computer", undefined], ["Asks you before each call", undefined]]],
  ["a connector marked signed in", { auth_profile_id: "login" }, LOGIN("declared_ready"), [["Marked as signed in", undefined], ["Runs on your computer", undefined], ["Asks you before each call", undefined]]],
  ["a connector whose sign-in was not checked", { auth_profile_id: "login" }, LOGIN("unchecked"), [["Sign-in not checked", undefined], ["Runs on your computer", undefined], ["Asks you before each call", undefined]]],
  ["a connector naming a sign-in the catalog lacks", { auth_profile_id: "gone" }, [], [["Sign-in not set up", "waiting"], ["Runs on your computer", undefined], ["Asks you before each call", undefined]]],
];

for (const [name, parts, signIns, expected] of FACTS) {
  test(`${name} reads ${expected.map(([text]) => text).join(", ")}`, () => {
    assert.deepEqual(
      viewOf([connector("github", parts)], [], signIns)[0].facts.map((fact) => [fact.text, fact.tone]),
      expected,
    );
  });
}

test("calls are the connector's own, newest first, each in words with its project and age", () => {
  const views = viewOf(
    [connector("github")],
    [
      call("op-old", { created_at_ms: NOW - 3 * 60 * 60_000, state: "denied" }),
      call("op-other", { server_id: "sentry" }),
      call("op-new", { created_at_ms: NOW, project_id: "studio", state: "awaiting_approval" }),
      call("op-mid", { created_at_ms: NOW - 5 * 60_000, state: "uncertain", tool: "create_issue" }),
      call("op-unknown-project", { created_at_ms: NOW - 2 * 24 * 60 * 60_000, project_id: "gone", state: "pending" }),
    ],
  );
  assert.deepEqual(views[0].calls, [
    { id: "studio:op-new", tool: "Search issues", detail: "Studio, just now", state: "waiting" },
    { id: "atlas:op-mid", tool: "Create issue", detail: "Atlas, 5m ago", state: "unknown" },
    { id: "atlas:op-old", tool: "Search issues", detail: "Atlas, 3h ago", state: "denied" },
    { id: "gone:op-unknown-project", tool: "Search issues", detail: "gone, 2d ago", state: "working" },
  ]);
});

const ENDINGS: readonly (readonly [ConnectorCall["state"], string])[] = [
  ["complete", "done"],
  ["awaiting_approval", "waiting"],
  ["pending", "working"],
  ["denied", "denied"],
  ["uncertain", "unknown"],
];

for (const [state, ending] of ENDINGS) {
  test(`every ${state} call ends as ${ending}`, () => {
    const calls = viewOf([connector("github")], [call("op-1", { state }), call("op-2", { state, tool: "create_issue" })])[0].calls;
    assert.deepEqual(
      calls.map((view) => view.state),
      [ending, ending],
    );
  });
}

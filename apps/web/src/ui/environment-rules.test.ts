import test from "node:test";
import assert from "node:assert/strict";
import { ENVIRONMENT_ATLAS, ENVIRONMENT_SHARED } from "../gallery/settings-fixtures.ts";
import { hasUrlCredentials, isSensitiveName, mergeEnvironment, mustBeSecret, recipientsText, variableDetail, variableNameProblem } from "./environment-rules.ts";

const AGENT_NAMES = { "claude-code": "Claude Code", codex: "Codex" };

const SENSITIVE_NAMES = ["API_KEY", "GITHUB_TOKEN", "CLIENT_SECRET", "DB_PASSWORD", "db_password", "SessionToken", "PGPASSWD", "AWS_CREDENTIALS", "AUTHORIZATION", "SESSION_COOKIE", "BEARER"];
for (const name of SENSITIVE_NAMES) {
  test(`${name} is a sensitive name`, () => assert.equal(isSensitiveName(name), true));
}

const PLAIN_NAMES = ["NODE_ENV", "LOG_LEVEL", "PORT", "DATABASE_URL", "TZ"];
for (const name of PLAIN_NAMES) {
  test(`${name} is not a sensitive name`, () => assert.equal(isSensitiveName(name), false));
}

const CREDENTIAL_URLS = ["postgres://user:example-value@db.example/app", "https://example-value@git.example/atlas.git", "  redis://:example-value@cache.example:6379"];
for (const value of CREDENTIAL_URLS) {
  test(`${value.trim()} carries credentials`, () => assert.equal(hasUrlCredentials(value), true));
}

const PUBLIC_VALUES = ["https://api.example/v1", "postgres://db.example/app", "dana@atlas.example", "https://api.example/users/@dana", "example-value"];
for (const value of PUBLIC_VALUES) {
  test(`${value} carries no credentials`, () => assert.equal(hasUrlCredentials(value), false));
}

test("a name ending in _URL must be secret only when its value carries credentials", () => {
  assert.equal(mustBeSecret("DATABASE_URL", "postgres://user:example-value@db.example/app"), true);
  assert.equal(mustBeSecret("database_url", "postgres://user:example-value@db.example/app"), true);
  assert.equal(mustBeSecret("DATABASE_URL", "postgres://db.example/app"), false);
  assert.equal(mustBeSecret("HOMEPAGE", "https://user:example-value@site.example"), false);
});

test("a sensitive name must be secret whatever its value", () => {
  assert.equal(mustBeSecret("API_KEY", ""), true);
  assert.equal(mustBeSecret("NODE_ENV", "development"), false);
});

const NAME_PROBLEMS: readonly [string, string | null][] = [
  ["NODE_ENV", null],
  ["_private", null],
  ["", "Use letters, digits and underscores"],
  ["2FAST", "Use letters, digits and underscores"],
  ["MY-VAR", "Use letters, digits and underscores"],
  ["WITH SPACE", "Use letters, digits and underscores"],
  ["GOBLINS_TOKEN", "Reserved for Goblins"],
  ["HERDR_SOCKET", "Reserved for Goblins"],
  ["HC_PORT", "Reserved for Goblins"],
];
for (const [name, problem] of NAME_PROBLEMS) {
  test(`the name "${name}" ${problem ? `is refused: ${problem}` : "is accepted"}`, () => assert.equal(variableNameProblem(name), problem));
}

test("mergeEnvironment lets a project's own variable win over the one for all projects", () => {
  const merged = mergeEnvironment(ENVIRONMENT_SHARED.variables, ENVIRONMENT_ATLAS.variables);
  const level = merged.find((variable) => variable.name === "LOG_LEVEL");
  assert.deepEqual(level, { ...ENVIRONMENT_ATLAS.variables[1], inherited_from: null });
});

test("mergeEnvironment marks what a project gets from all projects and lists everything by name", () => {
  const merged = mergeEnvironment(ENVIRONMENT_SHARED.variables, ENVIRONMENT_ATLAS.variables);
  assert.deepEqual(
    merged.map((variable) => [variable.name, variable.inherited_from]),
    [
      ["DATABASE_URL", null],
      ["LOG_LEVEL", null],
      ["NODE_ENV", "all_projects"],
      ["REGISTRY_TOKEN", "all_projects"],
    ],
  );
});

test("mergeEnvironment never gives an inherited secret a value", () => {
  const token = mergeEnvironment(ENVIRONMENT_SHARED.variables, []).find((variable) => variable.name === "REGISTRY_TOKEN");
  assert.ok(token);
  assert.equal("value" in token, false);
});

test("mergeEnvironment of nothing is nothing", () => {
  assert.deepEqual(mergeEnvironment([], []), []);
});

test("recipientsText names every agent by default and the named agents when limited", () => {
  assert.equal(recipientsText([], AGENT_NAMES), "every agent");
  assert.equal(recipientsText(["codex"], AGENT_NAMES), "Codex only");
  assert.equal(recipientsText(["claude-code", "codex"], AGENT_NAMES), "Claude Code and Codex only");
  assert.equal(recipientsText(["lantern"], AGENT_NAMES), "lantern only");
});

test("variableDetail reads where a variable comes from, when a secret changed and who receives it", () => {
  const [database, level, node, token] = mergeEnvironment(ENVIRONMENT_SHARED.variables, ENVIRONMENT_ATLAS.variables);
  assert.equal(variableDetail(database, AGENT_NAMES, "UTC"), "changed Dec 5, Claude Code and Codex only");
  assert.equal(variableDetail(level, AGENT_NAMES, "UTC"), "every agent");
  assert.equal(variableDetail(node, AGENT_NAMES, "UTC"), "from all projects, every agent");
  assert.equal(variableDetail(token, AGENT_NAMES, "UTC"), "from all projects, changed Dec 2, every agent");
});

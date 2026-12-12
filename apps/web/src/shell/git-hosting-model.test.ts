import assert from "node:assert/strict";
import test from "node:test";
import PINNED from "../gallery/git-hosting.json" with { type: "json" };
import { readIssues, readPageRead, readPullRequests, type Issue, type PullRequest } from "../git-hosting-api.ts";
import {
  chooseView,
  ISSUE_FILTERS,
  issueOutcome,
  issueRow,
  projectChoices,
  PULL_REQUEST_FILTERS,
  pullRequestOutcome,
  pullRequestRow,
  searchScore,
  shortAge,
  staleLine,
  type ListFilters,
  type ListOutcome,
  type PullRequestView,
} from "./git-hosting-model.ts";

const NOW = Date.UTC(2026, 11, 9, 12, 0);
const MINUTE = 60_000;
const PULL_REQUESTS = readPullRequests({ pull_requests: PINNED.pull_requests, fetched_at_ms: PINNED.fetched_at_ms, error: null }).rows;
const ISSUES = readIssues({ issues: PINNED.issues, fetched_at_ms: PINNED.fetched_at_ms, error: null }).rows;
const NAMES: Readonly<Record<string, string>> = { atlas: "Atlas", studio: "Studio" };
const projectName = (projectId: string) => NAMES[projectId] ?? projectId;
const numbers = (shown: ListOutcome<PullRequest | Issue>) => (shown.kind === "rows" ? shown.rows.map((row) => row.number) : shown.kind);
const pulls = (change: Partial<ListFilters<PullRequestView>>) => numbers(pullRequestOutcome(PULL_REQUESTS, { ...PULL_REQUEST_FILTERS, ...change }, NOW));

const FILTERED: readonly (readonly [string, Partial<ListFilters<PullRequestView>>, ReturnType<typeof numbers>])[] = [
  ["open pull requests, most recent activity first", {}, [48, 112, 47, 45, 109]],
  ["merged pull requests", { state: "merged" }, [41, 104]],
  ["closed pull requests", { state: "closed" }, [39]],
  ["mine", { whose: "mine" }, [47, 109]],
  ["the goblins'", { whose: "goblins" }, [48, 112]],
  ["one project", { projectId: "studio" }, [112, 109]],
  ["mine in one project", { whose: "mine", projectId: "atlas" }, [47]],
  ["a filter nothing matches", { whose: "goblins", projectId: "studio", state: "closed" }, "no-match"],
];

for (const [name, change, expected] of FILTERED) {
  test(`the pull request list shows ${name}`, () => {
    assert.deepEqual(pulls(change), expected);
  });
}

const SEARCHED: readonly (readonly [string, string, ReturnType<typeof numbers>])[] = [
  ["a number", "47", [47]],
  ["a number with its hash", "#45", [45]],
  ["words of the title in any order", "export stream", [48]],
  ["a branch", "sign-in-retry", [45]],
  ["an author", "outside", [45]],
  ["a repository, then by recency", "acme/studio", [112, 109]],
  ["any letter case", "PALETTE", [112]],
  ["nothing that matches", "kubernetes", "no-match"],
  ["blank space", "   ", [48, 112, 47, 45, 109]],
];

for (const [name, query, expected] of SEARCHED) {
  test(`a search finds ${name}`, () => {
    assert.deepEqual(pulls({ query }), expected);
  });
}

test("a search ranks the exact number over a title that merely holds it", () => {
  const titled = { ...PULL_REQUESTS[0], number: 9, title: "Mention 45 in the docs" };
  assert.ok(searchScore(PULL_REQUESTS[3], "45") > searchScore(titled, "45"));
});

const VIEWED: readonly (readonly [PullRequestView, ReturnType<typeof numbers>, string])[] = [
  ["recent", [48, 112, 47, 45, 109], "open"],
  ["needs-review", [48, 112, 45], "open"],
  ["failing", [47], "open"],
  ["merged-lately", [41], "merged"],
];

for (const [view, expected, state] of VIEWED) {
  test(`the ${view} view sets its state and shows what it is about`, () => {
    const filters = chooseView({ ...PULL_REQUEST_FILTERS, state: "closed" }, view);
    assert.equal(filters.state, view === "recent" ? "closed" : state);
    assert.deepEqual(numbers(pullRequestOutcome(PULL_REQUESTS, view === "recent" ? { ...filters, state: "open" } : filters, NOW)), expected);
  });
}

test("a list with no rows at all is empty, not a failed match", () => {
  assert.deepEqual(pullRequestOutcome([], PULL_REQUEST_FILTERS, NOW), { kind: "empty" });
  assert.deepEqual(issueOutcome([], ISSUE_FILTERS), { kind: "empty" });
});

const ISSUE_CASES: readonly (readonly [string, Partial<ListFilters<"recent" | "unlabeled" | "discussed">>, ReturnType<typeof numbers>])[] = [
  ["open issues, most recent first", {}, [50, 115, 44]],
  ["closed issues", { state: "closed" }, [30]],
  ["mine", { whose: "mine" }, [115]],
  ["unlabeled ones", { view: "unlabeled" }, [44]],
  ["discussed ones", { view: "discussed" }, [50, 115]],
  ["a label-free search", { query: "changelog" }, [44]],
];

for (const [name, change, expected] of ISSUE_CASES) {
  test(`the issue list shows ${name}`, () => {
    assert.deepEqual(numbers(issueOutcome(ISSUES, { ...ISSUE_FILTERS, ...change })), expected);
  });
}

const AGES: readonly (readonly [number, string])[] = [
  [0, "now"],
  [59_999, "now"],
  [MINUTE, "1m"],
  [59 * MINUTE, "59m"],
  [60 * MINUTE, "1h"],
  [23 * 60 * MINUTE + 59 * MINUTE, "23h"],
  [24 * 60 * MINUTE, "1d"],
  [7 * 24 * 60 * MINUTE, "1w"],
  [400 * 24 * 60 * MINUTE, "1y"],
  [-5 * MINUTE, "now"],
];

for (const [ago, expected] of AGES) {
  test(`a change ${ago} ms ago reads ${expected}`, () => {
    assert.equal(shortAge(NOW - ago, NOW), expected);
  });
}

test("a row shows its project, state, age, checks and size", () => {
  const draft = pullRequestRow(PULL_REQUESTS.find((row) => row.number === 109)!, projectName, NOW);
  const goblins = pullRequestRow(PULL_REQUESTS[0], projectName, NOW);
  assert.deepEqual(
    { project: goblins.project, state: goblins.state, age: goblins.age, ageLabel: goblins.ageLabel, checks: goblins.checks, additions: goblins.additions },
    { project: "Atlas", state: "open", age: "20m", ageLabel: "20 minutes ago", checks: "passed", additions: 184 },
  );
  assert.equal(draft.state, "draft");
  assert.equal(draft.checks, null);
  assert.equal(pullRequestRow(PULL_REQUESTS[1], projectName, NOW).checks, "not_run");
  assert.deepEqual(issueRow(ISSUES[0], projectName, NOW).labels, ["bug", "export"]);
});

test("the projects to narrow to are those the rows come from, by name", () => {
  assert.deepEqual(projectChoices(PULL_REQUESTS, projectName), [
    { id: "atlas", label: "Atlas" },
    { id: "studio", label: "Studio" },
  ]);
});

const STALE: readonly (readonly [string, string | null, number | null, string | null])[] = [
  ["a good read", null, NOW, null],
  ["a first read that failed", "GitHub's rate limit was reached", null, "GitHub's rate limit was reached"],
  ["a failed read with older rows", "GitHub could not be read", NOW - 12 * MINUTE, "GitHub could not be read, rows from 12 minutes ago"],
];

for (const [name, error, fetchedAtMs, expected] of STALE) {
  test(`${name} says ${expected ?? "nothing"}`, () => {
    assert.equal(staleLine({ error, fetchedAtMs }, NOW), expected);
  });
}

const PAGE = {
  page: {
    row: PINNED.pull_requests[0],
    body: "Streams it.",
    head: "a".repeat(40),
    checks: [{ name: "test", result: "passed", url: null }],
    comments: [],
    diff: null,
  },
  fetched_at_ms: NOW,
  error: null,
};

const REFUSED: readonly (readonly [string, () => unknown])[] = [
  ["a list with an unknown field", () => readPullRequests({ pull_requests: [], fetched_at_ms: null, error: null, html: "<b>" })],
  ["a row that is not https", () => readPullRequests({ pull_requests: [{ ...PINNED.pull_requests[0], url: "javascript:alert(1)" }], fetched_at_ms: null, error: null })],
  ["a title with a hidden reversal", () => readPullRequests({ pull_requests: [{ ...PINNED.pull_requests[0], title: "Fix ‮login" }], fetched_at_ms: null, error: null })],
  ["checks the engine does not write", () => readPullRequests({ pull_requests: [{ ...PINNED.pull_requests[0], checks: "green" }], fetched_at_ms: null, error: null })],
  ["an issue with eleven labels", () => readIssues({ issues: [{ ...PINNED.issues[0], labels: Array.from({ length: 11 }, (_, index) => `l${index}`) }], fetched_at_ms: null, error: null })],
  ["a page of another pull request", () => readPageRead(PAGE, "atlas", 47)],
  ["a page of another project", () => readPageRead(PAGE, "studio", 48)],
];

for (const [name, read] of REFUSED) {
  test(`the reader refuses ${name}`, () => {
    assert.throws(read);
  });
}

test("the pinned listing and a page read whole", () => {
  assert.equal(readPullRequests({ pull_requests: PINNED.pull_requests, fetched_at_ms: null, error: null }).rows.length, PINNED.pull_requests.length);
  assert.equal(readPageRead(PAGE, "atlas", 48).page?.body, "Streams it.");
});

test("a deployment link preserves the limits on checks and comments", () => {
  const checks = Array(50).fill(PAGE.page.checks[0]);
  const comments = Array(30).fill({ author: null, body: "Ready", created_at: "2026-01-01T00:00:00Z", url: "https://example.test/review" });
  const page = { ...PAGE.page, deploy_url: "https://example.test/preview", checks, comments };

  assert.equal(readPageRead({ ...PAGE, page }, "atlas", 48).page?.deploy_url, page.deploy_url);
  assert.throws(() => readPageRead({ ...PAGE, page: { ...page, checks: [...checks, checks[0]] } }, "atlas", 48), /does not understand/);
  assert.throws(() => readPageRead({ ...PAGE, page: { ...page, comments: [...comments, comments[0]] } }, "atlas", 48), /does not understand/);
});

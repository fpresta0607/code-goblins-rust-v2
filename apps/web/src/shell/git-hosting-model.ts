import type { Issue, Listed, PullRequest } from "../git-hosting-api.ts";
import type { CheckResult } from "../ui/check-result.ts";
import { formatAgo } from "../ui/figure-format.ts";
import type { IssueRowView, PullRequestRowView } from "../ui/git/git-types.ts";

export type StateFilter = "open" | "merged" | "closed";
export type WhoseFilter = "all" | "mine" | "goblins";
export type PullRequestView = "recent" | "needs-review" | "failing" | "merged-lately";
export type IssueView = "recent" | "unlabeled" | "discussed";
export type ListFilters<View extends string> = { view: View; state: StateFilter; whose: WhoseFilter; projectId: string | null; query: string };
export type ListOutcome<Row> = { kind: "rows"; rows: readonly Row[] } | { kind: "no-match" } | { kind: "empty" };

export const PULL_REQUEST_FILTERS: ListFilters<PullRequestView> = { view: "recent", state: "open", whose: "all", projectId: null, query: "" };
export const ISSUE_FILTERS: ListFilters<IssueView> = { view: "recent", state: "open", whose: "all", projectId: null, query: "" };

export const PULL_REQUEST_VIEWS: readonly { id: PullRequestView; label: string }[] = [
  { id: "recent", label: "Recent" },
  { id: "needs-review", label: "Needs review" },
  { id: "failing", label: "Failing checks" },
  { id: "merged-lately", label: "Recently merged" },
];
export const ISSUE_VIEWS: readonly { id: IssueView; label: string }[] = [
  { id: "recent", label: "Recent" },
  { id: "unlabeled", label: "Unlabeled" },
  { id: "discussed", label: "Discussed" },
];
export const STATE_WORDS: Readonly<Record<StateFilter, string>> = { open: "Open", merged: "Merged", closed: "Closed" };
export const WHOSE_WORDS: Readonly<Record<WhoseFilter, string>> = { all: "All", mine: "Mine", goblins: "Goblins'" };

const MINUTE_MS = 60_000;
const HOUR_MS = 60 * MINUTE_MS;
const DAY_MS = 24 * HOUR_MS;
const WEEK_MS = 7 * DAY_MS;
const RECENTLY_MERGED_MS = WEEK_MS;
const VIEW_STATES: Readonly<Record<PullRequestView, StateFilter | null>> = { recent: null, "needs-review": "open", failing: "open", "merged-lately": "merged" };
const CHECK_RESULTS: Readonly<Record<NonNullable<PullRequest["checks"]>, CheckResult>> = { passed: "passed", failed: "failed", pending: "not_run" };

type Hosted = Pick<PullRequest, "project_id" | "repository" | "number" | "title" | "author" | "updated_at" | "whose" | "state">;

export function chooseView(filters: ListFilters<PullRequestView>, view: PullRequestView): ListFilters<PullRequestView> {
  return { ...filters, view, state: VIEW_STATES[view] ?? filters.state };
}

export function shortAge(at: number, now: number): string {
  const ago = Math.max(0, now - at);
  if (ago < MINUTE_MS) return "now";
  if (ago < HOUR_MS) return `${Math.floor(ago / MINUTE_MS)}m`;
  if (ago < DAY_MS) return `${Math.floor(ago / HOUR_MS)}h`;
  if (ago < WEEK_MS) return `${Math.floor(ago / DAY_MS)}d`;
  if (ago < 365 * DAY_MS) return `${Math.floor(ago / WEEK_MS)}w`;
  return `${Math.floor(ago / (365 * DAY_MS))}y`;
}

const fold = (text: string) => text.normalize("NFKD").toLowerCase();

export function searchScore(row: Hosted & { head_branch?: string }, query: string): number {
  const needle = fold(query.trim());
  if (needle === "") return 1;
  if (String(row.number) === needle.replace(/^#/, "")) return 100;
  const title = fold(row.title);
  const terms = needle.split(/\s+/);
  if (title === needle) return 90;
  if (title.includes(needle)) return 80;
  if (terms.length > 1 && terms.every((term) => title.includes(term))) return 70;
  if (row.head_branch !== undefined && fold(row.head_branch).includes(needle)) return 60;
  if (fold(row.author ?? "").includes(needle)) return 50;
  if (fold(row.repository).includes(needle)) return 40;
  return 0;
}

const byRecency = (first: Hosted, second: Hosted) => Date.parse(second.updated_at) - Date.parse(first.updated_at);

function shown<Row extends Hosted & { head_branch?: string }>(rows: readonly Row[], filters: ListFilters<string>, matchesView: (row: Row) => boolean): readonly Row[] {
  const matching = rows.filter(
    (row) =>
      row.state === filters.state &&
      (filters.whose === "all" || row.whose === filters.whose) &&
      (filters.projectId === null || row.project_id === filters.projectId) &&
      matchesView(row) &&
      searchScore(row, filters.query) > 0,
  );
  return [...matching].sort((first, second) => searchScore(second, filters.query) - searchScore(first, filters.query) || byRecency(first, second));
}

function outcome<Row>(all: readonly Row[], rows: readonly Row[]): ListOutcome<Row> {
  if (all.length === 0) return { kind: "empty" };
  return rows.length === 0 ? { kind: "no-match" } : { kind: "rows", rows };
}

export function pullRequestOutcome(all: readonly PullRequest[], filters: ListFilters<PullRequestView>, now: number): ListOutcome<PullRequest> {
  const matchesView = (row: PullRequest) => {
    if (filters.view === "needs-review") return !row.is_draft && row.whose !== "mine" && row.checks !== "failed";
    if (filters.view === "failing") return row.checks === "failed";
    if (filters.view === "merged-lately") return now - Date.parse(row.updated_at) <= RECENTLY_MERGED_MS;
    return true;
  };
  return outcome(all, shown(all, filters, matchesView));
}

export function issueOutcome(all: readonly Issue[], filters: ListFilters<IssueView>): ListOutcome<Issue> {
  const matchesView = (row: Issue) => (filters.view === "unlabeled" ? row.labels.length === 0 : filters.view === "discussed" ? row.comments > 0 : true);
  return outcome(all, shown(all, filters, matchesView));
}

export function projectChoices(rows: readonly Pick<Hosted, "project_id">[], projectName: (projectId: string) => string): { id: string; label: string }[] {
  return [...new Set(rows.map((row) => row.project_id))].map((id) => ({ id, label: projectName(id) })).sort((first, second) => first.label.localeCompare(second.label));
}

export function staleLine(listed: Pick<Listed<unknown>, "error" | "fetchedAtMs">, now: number): string | null {
  if (listed.error === null) return null;
  return listed.fetchedAtMs === null ? listed.error : `${listed.error}, rows from ${formatAgo(listed.fetchedAtMs, now)}`;
}

export function pullRequestRow(row: PullRequest, projectName: (projectId: string) => string, now: number): PullRequestRowView {
  const at = Date.parse(row.updated_at);
  return {
    key: row.url,
    projectId: row.project_id,
    number: row.number,
    title: row.title,
    project: projectName(row.project_id),
    state: row.state === "open" && row.is_draft ? "draft" : row.state,
    age: shortAge(at, now),
    ageLabel: formatAgo(at, now),
    checks: row.checks === null ? null : CHECK_RESULTS[row.checks],
    additions: row.additions,
    deletions: row.deletions,
  };
}

export function issueRow(row: Issue, projectName: (projectId: string) => string, now: number): IssueRowView {
  const at = Date.parse(row.updated_at);
  return {
    key: row.url,
    number: row.number,
    title: row.title,
    project: projectName(row.project_id),
    state: row.state,
    age: shortAge(at, now),
    ageLabel: formatAgo(at, now),
    labels: row.labels,
    comments: row.comments,
    url: row.url,
  };
}

export function checkResult(checks: NonNullable<PullRequest["checks"]>): CheckResult {
  return CHECK_RESULTS[checks];
}

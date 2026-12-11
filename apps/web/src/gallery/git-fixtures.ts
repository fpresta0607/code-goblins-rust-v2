import { readIssues, readPullRequests } from "../git-hosting-api";
import { issueRow, pullRequestRow } from "../shell/git-hosting-model";
import { changeRow, changeViews, fileDiffViews, historyRow, parseDiff, parseStatus } from "../shell/git-model";
import type { ChangeRowView, DiffLine, FileDiffView, HistoryRowView, IssueRowView, NoteView, PullRequestRowView } from "../ui/git/git-types";
import HOSTED from "./git-hosting.json";

const NOW = Date.UTC(2026, 11, 8, 12);
const HOUR = 3_600_000;
const GOBLINS = [{ id: "fix-chat", name: "Pip" }];
const DIFF = [
  "diff --git a/src/auth/session.rs b/src/auth/session.rs",
  "--- a/src/auth/session.rs",
  "+++ b/src/auth/session.rs",
  "@@ -7,5 +7,6 @@ pub struct Session {",
  " impl Session {",
  "     pub fn new(token: Token) -> Self {",
  "-        let refresh_at = token.expiry();",
  "+        let refresh_at = token.expiry().saturating_sub(60);",
  "+        tracing::debug!(refresh_at, \"session refresh scheduled\");",
  "         Self { token, refresh_at }",
  "     }",
  "diff --git a/src/legacy.rs b/src/legacy.rs",
  "deleted file mode 100644",
  "--- a/src/legacy.rs",
  "+++ /dev/null",
  "@@ -1,2 +0,0 @@",
  "-pub fn old_refresh() {}",
  "-pub fn old_expiry() {}",
  "diff --git a/docs/flow.png b/docs/flow.png",
  "new file mode 100644",
  "Binary files /dev/null and b/docs/flow.png differ",
].join("\n");

const VIEWS = changeViews(parseStatus(" M src/auth/session.rs\n?? src/auth/refresh.rs\n D src/legacy.rs\nA  docs/flow.png"), parseDiff(DIFF));

export const CHANGE_ROWS: readonly ChangeRowView[] = VIEWS.map(changeRow);
export const SESSION_ROW: ChangeRowView = CHANGE_ROWS[0];
export const FLOW_ROW: ChangeRowView = CHANGE_ROWS[3];
export const SESSION_LINES: readonly DiffLine[] = VIEWS[0].diff?.lines ?? [];

export const HISTORY_ROWS: readonly HistoryRowView[] = [
  historyRow({ id: "4f2a91c8d0b6e3a17c55e2f09b8d4a6e1c3b7f20", subject: "Read the token expiry once", author: "goblins-bot", chat_id: "fix-chat", committed_at_ms: NOW - 2 * HOUR }, NOW, GOBLINS),
  historyRow({ id: "9c1e44b0a7d2f5e8c3b6a9d0e1f2a3b4c5d6e7f8", subject: "Start the login timeout fix", author: "Moss", committed_at_ms: NOW - 26 * HOUR }, NOW, GOBLINS),
];

export const COMMIT_FILES: readonly FileDiffView[] = fileDiffViews(parseDiff(DIFF));

export const SESSION_NOTES: ReadonlyMap<number, readonly NoteView[]> = new Map([[8, [{ id: "note-1", text: "Sixty seconds early is enough for the slow phones" }]]]);

const HOSTED_AT = Date.UTC(2026, 11, 9, 12);
const HOSTED_NAMES: Readonly<Record<string, string>> = { atlas: "Atlas", studio: "Studio" };
const hostedName = (projectId: string) => HOSTED_NAMES[projectId] ?? projectId;

export const PULL_REQUESTS = readPullRequests({ pull_requests: HOSTED.pull_requests, fetched_at_ms: HOSTED.fetched_at_ms, error: null }).rows;
export const PULL_REQUEST_ROWS: readonly PullRequestRowView[] = PULL_REQUESTS.map((row) => pullRequestRow(row, hostedName, HOSTED_AT));
export const ISSUE_ROWS: readonly IssueRowView[] = readIssues({ issues: HOSTED.issues, fetched_at_ms: HOSTED.fetched_at_ms, error: null }).rows.map((row) => issueRow(row, hostedName, HOSTED_AT));

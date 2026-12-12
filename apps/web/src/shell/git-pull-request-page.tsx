import { useState } from "react";
import type { GitHostingClient, PullRequestPage as Page } from "../git-hosting-api";
import { formatAgo } from "../ui/figure-format";
import type { NoteControls } from "../ui/git/diff-lines";
import type { LineRange, NoteView } from "../ui/git/git-types";
import { PullRequestPage, type PullRequestPageView } from "../ui/git/pull-request-page";
import { ready, type Loadable } from "../ui/loadable";
import { useLoadable } from "../ui/use-loadable";
import { useOperationPress } from "../use-operation-press";
import { checkResult, pullRequestRow, shortAge, staleLine } from "./git-hosting-model";
import { displayGitPath, fileDiffViews, parseDiff } from "./git-model";
import { MarkdownText } from "./markdown-text";
import { useShell } from "./shell-context";

type GitPullRequestPageProps = { client: GitHostingClient; projectId: string; number: number };
type OpenNote = LineRange & { path: string; head: string };
type SentNote = OpenNote & { note: NoteView };

export function GitPullRequestPage({ client, projectId, number }: GitPullRequestPageProps) {
  const { projects, crewSources, tiles, ceoChat, api, refresh } = useShell();
  const read = useLoadable((signal) => client.pullRequest(projectId, number, signal), `pull-request:${projectId}:${number}`);
  const sending = useOperationPress<"note">();
  const [sent, setSent] = useState<readonly SentNote[]>([]);
  const [open, setOpen] = useState<OpenNote | null>(null);
  const [draft, setDraft] = useState("");
  const now = Date.now();
  const projectName = (id: string) => projects.find((project) => project.id === id)?.name ?? id;

  const view = (page: Page): PullRequestPageView => ({
    row: pullRequestRow(page.row, projectName, now),
    url: page.row.url,
    deployUrl: page.deploy_url ?? null,
    branch: page.row.head_branch,
    author: page.row.author,
    description: page.body.trim() === "" ? null : <MarkdownText text={page.body} />,
    quest: page.row.quest === null ? null : { taskId: page.row.quest, title: crewSources.tasks.find((task) => task.id === page.row.quest)?.title ?? null },
    checks: page.checks.map((check) => ({ name: check.name, result: checkResult(check.result), url: check.url })),
    files: page.diff === null ? null : fileDiffViews(parseDiff(page.diff)),
    comments: page.comments.map((comment) => {
      const at = Date.parse(comment.created_at);
      return { key: comment.url, author: comment.author ?? "ghost", age: shortAge(at, now), ageLabel: formatAgo(at, now), body: <MarkdownText text={comment.body} /> };
    }),
  });

  const state = read.state;
  const found = state.status === "ready" ? state.data : null;
  const page = found?.page ?? null;
  const hasMoved = open !== null && page !== null && open.head !== page.head;
  const shown: Loadable<PullRequestPageView> =
    state.status !== "ready" ? state : state.data.page === null ? { status: "error", message: state.data.error ?? "GitHub could not be read" } : ready(view(state.data.page));

  const clearNote = () => {
    setOpen(null);
    setDraft("");
  };

  const send = (shownPage: Page, at: OpenNote, text: string) => {
    if (shownPage.head !== at.head) return;
    const location = at.end_line ? `lines ${at.line}-${at.end_line}` : `line ${at.line}`;
    const message = `Note on ${shownPage.row.repository}#${shownPage.row.number} at ${at.head.slice(0, 7)}, ${displayGitPath(at.path)} ${location}: ${text}`;
    void sending.press({ key: `note:${projectId}:${number}:${at.head}:${at.path}:${location}:${text}`, scope: "note" }, async (operationId) => {
      if (!ceoChat) throw new Error("The CEO is not running.");
      const latest = await client.pullRequest(projectId, number);
      if (!latest.page || latest.error) throw new Error("Could not confirm the pull request revision");
      if (latest.page.head !== at.head) {
        read.replace(latest);
        return;
      }
      await api.enqueueMessage(ceoChat.id, { id: operationId, text: message });
      setSent((current) => [...current, { ...at, note: { id: operationId, text, end_line: at.end_line } }]);
      clearNote();
      refresh();
    });
  };

  const notes = (path: string): NoteControls | undefined => {
    if (!ceoChat || page === null) return undefined;
    const byLine = new Map<number, NoteView[]>();
    for (const { line, note } of sent.filter((entry) => entry.path === path && entry.head === page.head)) byLine.set(line, [...(byLine.get(line) ?? []), note]);
    return {
      byLine,
      selection: !hasMoved && open?.path === path ? open : null,
      draft,
      isBusy: sending.busy !== null,
      onOpen: (range) => {
        if (hasMoved || open?.path !== path) setDraft("");
        setOpen({ path, head: page.head, ...range });
      },
      onDraftChange: setDraft,
      onCancel: clearNote,
      onSend: () => {
        if (open !== null && draft.trim() !== "") send(page, open, draft.trim());
      },
    };
  };

  return (
    <PullRequestPage
      key={page?.head}
      page={shown}
      readFile={page ? (path, signal) => client.pullRequestFile(projectId, number, page.head, path, signal) : undefined}
      staleLine={found && page !== null ? staleLine(found, now) : null}
      notes={notes}
      noteFailure={hasMoved ? "Note closed because the pull request changed" : sending.failure?.message}
      onOpenQuest={(taskId) => tiles.open({ kind: "quests", questId: taskId })}
      onRetry={read.reload}
    />
  );
}

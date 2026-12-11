import { useState } from "react";
import type { GitHostingClient, PullRequestPage as Page } from "../git-hosting-api";
import { formatAgo } from "../ui/figure-format";
import type { NoteControls } from "../ui/git/diff-lines";
import type { NoteView } from "../ui/git/git-types";
import { PullRequestPage, type PullRequestPageView } from "../ui/git/pull-request-page";
import { ready, type Loadable } from "../ui/loadable";
import { useLoadable } from "../ui/use-loadable";
import { useOperationPress } from "../use-operation-press";
import { checkResult, pullRequestRow, shortAge, staleLine } from "./git-hosting-model";
import { fileDiffViews, parseDiff } from "./git-model";
import { MarkdownText } from "./markdown-text";
import { useShell } from "./shell-context";

type GitPullRequestPageProps = { client: GitHostingClient; projectId: string; number: number };
type SentNote = { path: string; line: number; note: NoteView };

export function GitPullRequestPage({ client, projectId, number }: GitPullRequestPageProps) {
  const { projects, crewSources, tiles, ceoChat, api, refresh } = useShell();
  const read = useLoadable((signal) => client.pullRequest(projectId, number, signal), `pull-request:${projectId}:${number}`);
  const sending = useOperationPress<"note">();
  const [sent, setSent] = useState<readonly SentNote[]>([]);
  const [open, setOpen] = useState<{ path: string; line: number } | null>(null);
  const [draft, setDraft] = useState("");
  const now = Date.now();
  const projectName = (id: string) => projects.find((project) => project.id === id)?.name ?? id;

  const view = (page: Page): PullRequestPageView => ({
    row: pullRequestRow(page.row, projectName, now),
    url: page.row.url,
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
  const shown: Loadable<PullRequestPageView> =
    state.status !== "ready" ? state : state.data.page === null ? { status: "error", message: state.data.error ?? "GitHub could not be read" } : ready(view(state.data.page));

  const send = (shownPage: Page, at: { path: string; line: number }, text: string) => {
    const message = `Note on ${shownPage.row.repository}#${shownPage.row.number} at ${shownPage.head.slice(0, 7)}, ${at.path} line ${at.line}: ${text}`;
    void sending.press({ key: `note:${projectId}:${number}:${at.path}:${at.line}:${text}`, scope: "note" }, async (operationId) => {
      if (!ceoChat) throw new Error("The CEO is not running.");
      await api.enqueueMessage(ceoChat.id, { id: operationId, text: message });
      setSent((current) => [...current, { ...at, note: { id: operationId, text } }]);
      setOpen(null);
      setDraft("");
      refresh();
    });
  };

  const notes = (path: string): NoteControls | undefined => {
    if (!ceoChat || page === null) return undefined;
    const byLine = new Map<number, NoteView[]>();
    for (const { line, note } of sent.filter((entry) => entry.path === path)) byLine.set(line, [...(byLine.get(line) ?? []), note]);
    return {
      byLine,
      openLine: open?.path === path ? open.line : null,
      draft,
      isBusy: sending.busy !== null,
      onOpen: (line) => {
        setOpen({ path, line });
        setDraft("");
      },
      onDraftChange: setDraft,
      onSend: () => {
        if (open !== null && draft.trim() !== "") send(page, open, draft.trim());
      },
    };
  };

  return (
    <PullRequestPage
      page={shown}
      staleLine={found && page !== null ? staleLine(found, now) : null}
      notes={notes}
      noteFailure={sending.failure?.message}
      onOpenQuest={(taskId) => tiles.open({ kind: "quests", questId: taskId })}
      onRetry={read.reload}
    />
  );
}

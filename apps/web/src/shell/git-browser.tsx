import { useMemo } from "react";
import { Icon } from "../Icon";
import { createProjectClient } from "../project-api";
import { ChangeDetail } from "../ui/git/change-detail";
import { emptyPanel } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { CommitDetail } from "../ui/git/commit-detail";
import { DeliveryForm } from "../ui/git/delivery-form";
import { GitList } from "../ui/git/git-list";
import type { DiffLine } from "../ui/git/git-types";
import { mapLoadable, ready, type Loadable } from "../ui/loadable";
import { TwoPane } from "../ui/two-pane";
import { useLoadable } from "../ui/use-loadable";
import type { Project } from "../workspace-api";
import { fileKind, fileRefusal } from "./files-model";
import { addedLines, changeNote, changeRow, changeViews, fileDiffViews, gitRefusal, historyRow, parseDiff, parseStatus } from "./git-model";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";
import type { GitSelection } from "./tile-layout";
import { useGitDelivery } from "./use-git-delivery";
import { GitSectionMenu } from "./git-section-menu";
import { useGitReview } from "./use-git-review";
import { useServedPoll } from "./use-served-poll";

const CHANGES_POLL_MS = 5000;

export function GitBrowser({ tileId, project, selection }: { tileId: string; project: Project; selection: GitSelection | null }) {
  const { token, tiles, chats } = useShell();
  const client = useMemo(() => createProjectClient(token), [token]);
  const work = useServedPoll(async (signal) => {
    const [changes, gates] = await Promise.all([client.changes(project.id, signal), client.gates(project.id, signal)]);
    return { changes, gates };
  }, CHANGES_POLL_MS);
  const changes = work.state.status === "ready" ? work.state.data.changes : null;
  const head = changes?.head ?? null;
  const summary = changes?.summary ?? "";
  const diff = changes?.diff ?? "";
  const views = useMemo(() => changeViews(parseStatus(summary), parseDiff(diff)), [summary, diff]);
  const history = useLoadable((signal) => client.history(project.id, signal), `history:${project.id}:${head ?? ""}`);
  const delivery = useGitDelivery(client, project.id, changes, views.length > 0, work.state.status === "ready" ? work.state.data.gates : [], work.refresh);
  const review = useGitReview(client, project.id, head, work.refresh);

  const selected = selection?.kind === "change" ? (views.find((view) => view.path === selection.path) ?? null) : null;
  const isNewFile = selected?.status === "untracked" && !selected.path.endsWith("/");
  const newFile = useLoadable(isNewFile ? (signal) => client.file(project.id, selected.path, signal) : null, `new:${project.id}:${head}:${selected?.path ?? ""}`);
  const commits = history.state.status === "ready" ? history.state.data.commits : [];
  const commit = selection?.kind === "commit" ? (commits.find((candidate) => candidate.id === selection.id) ?? null) : null;
  const commitDiff = useLoadable(commit ? (signal) => client.commitDiff(project.id, commit.id, signal) : null, `commit:${commit?.id ?? ""}`);
  const select = (next: GitSelection | null) => {
    review.reset();
    tiles.open({ kind: "git", section: "changes", projectId: project.id, selection: next }, tileId);
  };

  const refusal = isNewFile && newFile.state.status === "error" ? fileRefusal(newFile.state.message) : null;
  const lines: Loadable<readonly DiffLine[]> = isNewFile ? mapLoadable(newFile.state, (file) => addedLines(file.content)) : ready(selected?.diff?.lines ?? []);
  const isEditable = selected !== null && review.canEdit && selected.status !== "deleted" && !selected.path.endsWith("/") && !selected.diff?.isBinary && fileKind(selected.path).kind === "text";
  const changesNote = work.state.status === "error" ? gitRefusal(work.state.message) : null;

  return (
    <TileFrame
      tileId={tileId}
      data-feature="git"
      lead={<Icon name="repo" />}
      name="Git"
      heading={<GitSectionMenu tileId={tileId} section="changes" />}
      detail={
        <>
          {project.name}
          {changes?.branch && <span className="font-mono">{changes.branch}</span>}
        </>
      }
    >
      <TwoPane
        data-feature="git-diff"
        isDetailOpen={selection !== null}
        backTitle={selection?.kind === "commit" ? "History" : "Changes"}
        onBack={() => select(null)}
        list={
          <GitList
            changes={mapLoadable(work.state, () => views.map(changeRow))}
            changesNote={changesNote}
            staleError={work.staleError}
            selectedPath={selected?.path ?? null}
            delivery={
              delivery.step && (
                <DeliveryForm
                  key={delivery.step.kind}
                  step={delivery.step}
                  isBusy={delivery.isBusy}
                  failure={delivery.failure}
                  onCommit={delivery.commit}
                  onShip={delivery.ship}
                  onMerge={delivery.merge}
                />
              )
            }
            outcome={delivery.outcome}
            history={mapLoadable(history.state, (list) => list.commits.map((item) => historyRow(item, Date.now(), chats)))}
            selectedCommit={commit?.id ?? null}
            onSelectChange={(path) => select({ kind: "change", path })}
            onSelectCommit={(id) => select({ kind: "commit", id })}
            onRetry={work.refresh}
            onRetryHistory={history.reload}
          />
        }
        detail={
          selected ? (
            <ChangeDetail
              key={selected.path}
              projectId={project.id}
              folder={project.cwd}
              readFile={isNewFile ? undefined : async (path, signal) => (await client.file(project.id, path, signal)).content}
              revision={`${head}:${diff}`}
              row={changeRow(selected)}
              note={refusal ?? changeNote(selected)}
              lines={lines}
              boundary={review.boundary}
              edit={review.edit(selected.path)}
              onEdit={isEditable ? () => review.startEdit(selected.path) : undefined}
              notes={selected.status === "deleted" ? undefined : review.notes(selected.path)}
              failure={review.failure}
              onRetry={isNewFile ? newFile.reload : work.refresh}
            />
          ) : commit ? (
            <CommitDetail key={commit.id} readFile={(path, signal) => client.commitFile(project.id, commit.id, path, signal)} row={historyRow(commit, Date.now(), chats)} files={mapLoadable(commitDiff.state, (found) => fileDiffViews(parseDiff(found.diff)))} onRetry={commitDiff.reload} />
          ) : (
            <EmptyState
              {...emptyPanel(changes && views.length === 0 ? "no-changes" : "nothing-open", {
                "open-change": views.length ? () => select({ kind: "change", path: views[0].path }) : undefined,
                "open-files": () => tiles.open({ kind: "files", projectId: project.id, path: null }, tileId),
              })}
              isSecondary={!!delivery.step}
              onBack={() => tiles.open({ kind: "git", section: "changes", projectId: null, selection: null }, tileId)}
            />
          )
        }
      />
    </TileFrame>
  );
}

import { useState } from "react";
import { Icon } from "../Icon";
import { emptyPanel } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { IconButton } from "../ui/icon-button";
import { ListControls } from "../ui/git/list-controls";
import { PullRequestRow } from "../ui/git/pull-request-row";
import { Loaded } from "../ui/loaded";
import { PanelBody } from "../ui/panel-body";
import { StateLine } from "../ui/state-line";
import { TwoPane } from "../ui/two-pane";
import { chooseView, projectChoices, PULL_REQUEST_FILTERS, PULL_REQUEST_VIEWS, pullRequestOutcome, pullRequestRow, STATE_WORDS, staleLine, WHOSE_WORDS, type StateFilter, type WhoseFilter } from "./git-hosting-model";
import { GitPullRequestPage } from "./git-pull-request-page";
import { GitSectionMenu } from "./git-section-menu";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";
import type { GitSelection } from "./tile-layout";
import { useGitHosting } from "./use-git-hosting";

const STATES: readonly StateFilter[] = ["open", "merged", "closed"];
const WHOSE: readonly WhoseFilter[] = ["all", "mine", "goblins"];

type PullRequestSelection = Extract<GitSelection, { kind: "pull-request" }>;

export function GitPullRequests({ tileId, selection }: { tileId: string; selection: PullRequestSelection | null }) {
  const { projects, tiles, isPhone, addProject } = useShell();
  const hosting = useGitHosting((client, signal) => client.pullRequests(signal));
  const [filters, setFilters] = useState(PULL_REQUEST_FILTERS);
  const now = Date.now();
  const projectName = (projectId: string) => projects.find((project) => project.id === projectId)?.name ?? projectId;
  const select = (next: PullRequestSelection | null) => tiles.open({ kind: "git", section: "pull-requests", projectId: null, selection: next }, tileId);
  const listed = hosting.state.status === "ready" ? hosting.state.data : null;
  const stale = listed ? staleLine(listed, now) : null;
  const isEmpty = listed !== null && stale === null && listed.rows.length === 0;
  const hasLines = Boolean(hosting.refreshFailure || hosting.staleError || stale);

  const list = (
    <div data-feature="git-pull-requests" className="flex h-full flex-col">
      {(hasLines || !isEmpty) && (
        <PanelBody>
          {hosting.refreshFailure && <StateLine kind="error" text={hosting.refreshFailure} />}
          {hosting.staleError && <StateLine kind="error" text={hosting.staleError} onRetry={hosting.retry} />}
          {stale && <StateLine kind="error" text={stale} onRetry={isPhone ? undefined : hosting.refresh} />}
          <Loaded state={hosting.state} unavailable="Pull requests are not reported yet" onRetry={hosting.retry}>
            {({ rows }) => {
              const shown = pullRequestOutcome(rows, filters, now);
              if (shown.kind === "empty") return null;
              return (
                <>
                  <ListControls
                    views={{ label: "Views", choices: PULL_REQUEST_VIEWS, value: filters.view, onChoose: (view) => setFilters(chooseView(filters, view)) }}
                    projects={{ choices: projectChoices(rows, projectName), value: filters.projectId, onChoose: (projectId) => setFilters({ ...filters, projectId }) }}
                    states={{ label: "State", choices: STATES.map((id) => ({ id, label: STATE_WORDS[id] })), value: filters.state, onChoose: (state) => setFilters({ ...filters, state }) }}
                    whose={{ label: "Whose", choices: WHOSE.map((id) => ({ id, label: WHOSE_WORDS[id] })), value: filters.whose, onChoose: (whose) => setFilters({ ...filters, whose }) }}
                    query={filters.query}
                    onQuery={(query) => setFilters({ ...filters, query })}
                  />
                  {shown.kind === "rows" ? (
                    <div role="list" aria-label="Pull requests" className="grid gap-1">
                      {shown.rows.map((row) => {
                        const view = pullRequestRow(row, projectName, now);
                        const isActive = selection?.projectId === row.project_id && selection.number === row.number;
                        return (
                          <div role="listitem" key={view.key}>
                            <PullRequestRow row={view} isActive={isActive} onOpen={() => select({ kind: "pull-request", projectId: row.project_id, number: row.number })} />
                          </div>
                        );
                      })}
                    </div>
                  ) : (
                    <StateLine kind="note" text="No matches" />
                  )}
                </>
              );
            }}
          </Loaded>
        </PanelBody>
      )}
      {isEmpty && <EmptyState {...emptyPanel("pull-requests", { "add-project": addProject })} />}
    </div>
  );

  return (
    <TileFrame
      tileId={tileId}
      data-feature="git"
      lead={<Icon name="repo" />}
      name="Git"
      heading={<GitSectionMenu tileId={tileId} section="pull-requests" />}
      action={!isPhone && <IconButton icon="refresh" label="Refresh" disabled={hosting.isRefreshing} onClick={hosting.refresh} />}
    >
      {selection === null ? (
        list
      ) : (
        <TwoPane
          isDetailOpen
          backTitle="Pull requests"
          onBack={() => select(null)}
          list={list}
          detail={<GitPullRequestPage key={`${selection.projectId}:${selection.number}`} client={hosting.client} projectId={selection.projectId} number={selection.number} />}
        />
      )}
    </TileFrame>
  );
}

import { useState } from "react";
import { Icon } from "../Icon";
import { emptyPanel } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { IconButton } from "../ui/icon-button";
import { IssueRow } from "../ui/git/issue-row";
import { ListControls } from "../ui/git/list-controls";
import { Loaded } from "../ui/loaded";
import { PanelBody } from "../ui/panel-body";
import { StateLine } from "../ui/state-line";
import { ISSUE_FILTERS, ISSUE_VIEWS, issueOutcome, issueRow, projectChoices, STATE_WORDS, staleLine, WHOSE_WORDS, type StateFilter, type WhoseFilter } from "./git-hosting-model";
import { GitSectionMenu } from "./git-section-menu";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";
import { useGitHosting } from "./use-git-hosting";

const STATES: readonly StateFilter[] = ["open", "closed"];
const WHOSE: readonly WhoseFilter[] = ["all", "mine"];

export function GitIssues({ tileId }: { tileId: string }) {
  const { projects, isPhone, addProject } = useShell();
  const hosting = useGitHosting((client, signal) => client.issues(signal));
  const [filters, setFilters] = useState(ISSUE_FILTERS);
  const now = Date.now();
  const projectName = (projectId: string) => projects.find((project) => project.id === projectId)?.name ?? projectId;
  const listed = hosting.state.status === "ready" ? hosting.state.data : null;
  const stale = listed ? staleLine(listed, now) : null;
  const isEmpty = listed !== null && stale === null && listed.rows.length === 0;
  const hasLines = Boolean(hosting.refreshFailure || hosting.staleError || stale);

  return (
    <TileFrame
      tileId={tileId}
      data-feature="git"
      lead={<Icon name="repo" />}
      name="Git"
      heading={<GitSectionMenu tileId={tileId} section="issues" />}
      action={!isPhone && <IconButton icon="refresh" label="Refresh" disabled={hosting.isRefreshing} onClick={hosting.refresh} />}
    >
      <div data-feature="git-issues" className="flex h-full flex-col">
        {(hasLines || !isEmpty) && (
          <PanelBody>
            {hosting.refreshFailure && <StateLine kind="error" text={hosting.refreshFailure} />}
            {hosting.staleError && <StateLine kind="error" text={hosting.staleError} onRetry={hosting.retry} />}
            {stale && <StateLine kind="error" text={stale} onRetry={isPhone ? undefined : hosting.refresh} />}
            <Loaded state={hosting.state} unavailable="Issues are not reported yet" onRetry={hosting.retry}>
              {({ rows }) => {
                const shown = issueOutcome(rows, filters);
                if (shown.kind === "empty") return null;
                return (
                  <>
                    <ListControls
                      views={{ label: "Views", choices: ISSUE_VIEWS, value: filters.view, onChoose: (view) => setFilters({ ...filters, view }) }}
                      projects={{ choices: projectChoices(rows, projectName), value: filters.projectId, onChoose: (projectId) => setFilters({ ...filters, projectId }) }}
                      states={{ label: "State", choices: STATES.map((id) => ({ id, label: STATE_WORDS[id] })), value: filters.state, onChoose: (state) => setFilters({ ...filters, state }) }}
                      whose={{ label: "Whose", choices: WHOSE.map((id) => ({ id, label: WHOSE_WORDS[id] })), value: filters.whose, onChoose: (whose) => setFilters({ ...filters, whose }) }}
                      query={filters.query}
                      onQuery={(query) => setFilters({ ...filters, query })}
                    />
                    {shown.kind === "rows" ? (
                      <div role="list" aria-label="Issues" className="grid gap-1">
                        {shown.rows.map((row) => {
                          const view = issueRow(row, projectName, now);
                          return (
                            <div role="listitem" key={view.key}>
                              <IssueRow row={view} />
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
        {isEmpty && <EmptyState {...emptyPanel("issues", { "add-project": addProject })} />}
      </div>
    </TileFrame>
  );
}

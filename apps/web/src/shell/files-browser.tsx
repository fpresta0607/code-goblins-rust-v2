import { useMemo, useRef, useState } from "react";
import { Icon } from "../Icon";
import { createProjectClient } from "../project-api";
import { createSettingsClient } from "../settings-api";
import { emptyPanel } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { FileView } from "../ui/files/file-view";
import { FilesList } from "../ui/files/files-list";
import { mapLoadable } from "../ui/loadable";
import { TwoPane } from "../ui/two-pane";
import type { Project } from "../workspace-api";
import { baseName, fileIcon, fileListView, folderOf, ROOT_LABEL, shownDetail } from "./files-model";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";
import { useFileShown } from "./use-file-shown";
import { useServedPoll } from "./use-served-poll";

const FILES_POLL_MS = 10_000;

export function FilesBrowser({ tileId, project, path }: { tileId: string; project: Project; path: string | null }) {
  const { token, tiles, newQuest } = useShell();
  const settings = useMemo(() => createSettingsClient(token), [token]);
  const client = useMemo(() => createProjectClient(token), [token]);
  const list = useServedPoll((signal) => settings.projectFileList(project.id, signal), FILES_POLL_MS);
  const shown = useFileShown(client, project.id, path);
  const [folder, setFolder] = useState(() => (path ? folderOf(path) : ""));
  const [query, setQuery] = useState("");
  const searchRef = useRef<HTMLInputElement>(null);
  const pickProject = () => tiles.choose(tileId, { kind: "files", projectId: null, path: null });
  const openFile = (filePath: string | null) => tiles.choose(tileId, { kind: "files", projectId: project.id, path: filePath });

  if (path === null && list.state.status === "ready" && list.state.data.paths.length === 0 && !list.staleError) {
    return (
      <TileFrame tileId={tileId} data-feature="files" lead={<Icon name="folder" />} name="Files" detail={project.name}>
        <EmptyState {...emptyPanel("no-files", { "new-quest": newQuest })} onBack={pickProject} />
      </TileFrame>
    );
  }

  return (
    <TileFrame tileId={tileId} data-feature="files" lead={<Icon name="folder" />} name="Files" detail={project.name}>
      <TwoPane
        data-feature="file-view"
        isDetailOpen={path !== null}
        backTitle={folder || ROOT_LABEL}
        onBack={() => openFile(null)}
        list={
          <FilesList
            searchRef={searchRef}
            query={query}
            listing={mapLoadable(list.state, (files) => fileListView(files, folder, query))}
            staleError={list.staleError}
            openPath={path}
            onQueryChange={setQuery}
            onOpenFolder={setFolder}
            onOpenFile={openFile}
            onRetry={list.refresh}
          />
        }
        detail={
          path === null ? (
            <EmptyState {...emptyPanel("no-file-open", { "find-file": () => searchRef.current?.focus() })} onBack={pickProject} />
          ) : (
            <FileView
              name={baseName(path)}
              icon={fileIcon(path)}
              detail={shownDetail(path, shown.state.status === "ready" ? shown.state.data : null)}
              shown={shown.state}
              onRetry={shown.reload}
            />
          )
        }
      />
    </TileFrame>
  );
}

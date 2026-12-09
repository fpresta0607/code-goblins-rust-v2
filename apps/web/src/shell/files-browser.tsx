import { useMemo, useState } from "react";
import { Icon } from "../Icon";
import { createProjectClient } from "../project-api";
import { createSettingsClient } from "../settings-api";
import { FileView } from "../ui/files/file-view";
import { FilesList } from "../ui/files/files-list";
import { mapLoadable } from "../ui/loadable";
import { StateLine } from "../ui/state-line";
import { TwoPane } from "../ui/two-pane";
import type { Project } from "../workspace-api";
import { baseName, fileIcon, fileListView, folderOf, ROOT_LABEL, shownDetail } from "./files-model";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";
import { useFileShown } from "./use-file-shown";
import { useServedPoll } from "./use-served-poll";

const FILES_POLL_MS = 10_000;

export function FilesBrowser({ tileId, project, path }: { tileId: string; project: Project; path: string | null }) {
  const { token, tiles } = useShell();
  const settings = useMemo(() => createSettingsClient(token), [token]);
  const client = useMemo(() => createProjectClient(token), [token]);
  const list = useServedPoll((signal) => settings.projectFileList(project.id, signal), FILES_POLL_MS);
  const shown = useFileShown(client, project.id, path);
  const [folder, setFolder] = useState(() => (path ? folderOf(path) : ""));
  const [query, setQuery] = useState("");
  const openFile = (filePath: string | null) => tiles.choose(tileId, { kind: "files", projectId: project.id, path: filePath });

  return (
    <TileFrame tileId={tileId} data-feature="files" lead={<Icon name="folder" />} name="Files" detail={project.name}>
      <TwoPane
        data-feature="file-view"
        isDetailOpen={path !== null}
        backTitle={folder || ROOT_LABEL}
        onBack={() => openFile(null)}
        list={
          <FilesList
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
            <div className="px-4 pt-2">
              <StateLine kind="note" text="No file open" />
            </div>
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

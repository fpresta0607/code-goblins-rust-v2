import appIcon from "../assets/roster/brand/app-icon-192.png";
import type { FileListView } from "../ui/files/file-types";
import { FileView } from "../ui/files/file-view";
import { FilesList } from "../ui/files/files-list";
import { ready, type Loadable } from "../ui/loadable";
import { ProjectPicker } from "../ui/project-picker";
import { FOLDER_LIST, NO_MATCH_LIST, PROJECT_ROWS, QUEST_ROWS, ROOT_LIST, SEARCH_LIST, SESSION_SOURCE } from "./files-fixtures";
import { noop } from "./fixtures";
import { GallerySection } from "./gallery-section";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

const FAILED = { status: "error", message: "The controller did not answer" } as const;
const list = (detail: string, listing: Loadable<FileListView>, query = "", staleError?: string) => (
  <StateTile isBare icon="folder" name="Files" detail={detail}>
    <FilesList query={query} listing={listing} staleError={staleError} openPath="src/auth/session.rs" onQueryChange={noop} onOpenFolder={noop} onOpenFile={noop} onRetry={noop} />
  </StateTile>
);

export function FilesSection() {
  return (
    <GallerySection id="files" title="Files">
      <StateGrid title="Files states">
        <StateTile isBare icon="folder" name="Files" detail="choose a project">
          <ProjectPicker projects={PROJECT_ROWS} quests={QUEST_ROWS} onChoose={noop} />
        </StateTile>
        <StateTile isBare icon="folder" name="Files" detail="no projects">
          <ProjectPicker projects={[]} quests={[]} onAddProject={noop} onChoose={noop} />
        </StateTile>
        {list("all files", ready(ROOT_LIST))}
        {list("in a folder", ready(FOLDER_LIST))}
        {list("search", ready(SEARCH_LIST), "session")}
        {list("nothing matches", ready(NO_MATCH_LIST), "zebra")}
        {list("loading", { status: "loading" })}
        {list("not served", { status: "unavailable" })}
        {list("error", FAILED)}
        {list("read failed", ready(ROOT_LIST), "", FAILED.message)}
        <StateTile isBare icon="file" name="Files" detail="text">
          <FileView name="session.rs" icon="file" detail="4 lines" shown={ready({ kind: "text", content: SESSION_SOURCE })} onRetry={noop} />
        </StateTile>
        <StateTile isBare icon="image" name="Files" detail="picture">
          <FileView name="diagram.png" icon="image" detail="192 by 192" shown={ready({ kind: "picture", url: appIcon, width: 192, height: 192 })} onRetry={noop} />
        </StateTile>
        <StateTile isBare icon="file" name="Files" detail="too large">
          <FileView name="build.log" icon="file" detail={null} shown={ready({ kind: "note", text: "Too large to show" })} onRetry={noop} />
        </StateTile>
        <StateTile isBare icon="file" name="Files" detail="other kind">
          <FileView name="manual.pdf" icon="file" detail="PDF document" shown={ready({ kind: "note", text: "Not shown here" })} onRetry={noop} />
        </StateTile>
        <StateTile isBare icon="file" name="Files" detail="empty file">
          <FileView name="notes.md" icon="file" detail="0 lines" shown={ready({ kind: "text", content: "" })} onRetry={noop} />
        </StateTile>
        <StateTile isBare icon="file" name="Files" detail="file failed">
          <FileView name="session.rs" icon="file" detail={null} shown={FAILED} onRetry={noop} />
        </StateTile>
      </StateGrid>
    </GallerySection>
  );
}

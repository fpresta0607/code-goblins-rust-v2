import type { Ref } from "react";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { PanelBody } from "../panel-body";
import { StateLine } from "../state-line";
import { TextField } from "../text-field";
import { FileRow } from "./file-row";
import type { FileListView, FileRowView } from "./file-types";

type FilesListProps = {
  searchRef?: Ref<HTMLInputElement>;
  query: string;
  listing: Loadable<FileListView>;
  staleError?: string;
  openPath: string | null;
  onQueryChange: (query: string) => void;
  onOpenFolder: (path: string) => void;
  onOpenFile: (path: string) => void;
  onRetry: () => void;
};

export function FilesList({ searchRef, query, listing, staleError, openPath, onQueryChange, onOpenFolder, onOpenFile, onRetry }: FilesListProps) {
  const rowFor = (row: FileRowView) => (
    <FileRow key={row.path} row={row} isActive={row.path === openPath} onClick={() => (row.isFolder ? onOpenFolder(row.path) : onOpenFile(row.path))} />
  );
  return (
    <PanelBody>
      <TextField ref={searchRef} icon="search" label="Search files" value={query} onChange={onQueryChange} />
      {staleError && <StateLine kind="error" text={staleError} onRetry={onRetry} />}
      <Loaded state={listing} unavailable="Files are not reported yet" onRetry={onRetry}>
        {(view) =>
          view.kind === "search" ? (
            <ListGroup label="Matches">
              {view.rows.length === 0 ? <StateLine kind="note" text="Nothing matches" /> : view.rows.map(rowFor)}
              {view.moreCount > 0 && <StateLine kind="note" text={`${view.moreCount} more`} />}
            </ListGroup>
          ) : (
            <ListGroup label={view.label}>
              {view.up && rowFor({ path: view.up.path, name: view.up.title, icon: "back", hint: "Up", isFolder: true })}
              {view.rows.length === 0 ? <StateLine kind="note" text="No files yet" /> : view.rows.map(rowFor)}
              {view.isTruncated && <StateLine kind="note" text="Some files are not listed" />}
            </ListGroup>
          )
        }
      </Loaded>
    </PanelBody>
  );
}

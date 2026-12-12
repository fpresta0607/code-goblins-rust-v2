import { useState } from "react";
import type { ProjectClient } from "../project-api";
import type { EditControls } from "../ui/git/change-detail";
import type { LineRange } from "../ui/git/git-types";
import type { NoteControls } from "../ui/git/diff-lines";
import { mapLoadable } from "../ui/loadable";
import { useLoadable } from "../ui/use-loadable";
import { useOperationPress } from "../use-operation-press";
import { notesByLine, reviewBoundary } from "./git-model";

export function useGitReview(client: ProjectClient, projectId: string, head: string | null, onSaved: () => void) {
  const permissions = useLoadable((signal) => client.permissions(projectId, signal), `permissions:${projectId}`);
  const notes = useLoadable((signal) => client.notes(projectId, signal), `notes:${projectId}:${head}`);
  const operation = useOperationPress<"save" | "note">();
  const [editingPath, setEditingPath] = useState<string | null>(null);
  const editFile = useLoadable(editingPath === null ? null : (signal) => client.file(projectId, editingPath, signal), `edit:${editingPath ?? ""}`);
  const [selection, setSelection] = useState<(LineRange & { head: string | null }) | null>(null);
  const [noteDraft, setNoteDraft] = useState("");
  const isBusy = operation.busy !== null;
  const failureOf = (scope: "save" | "note") => (operation.failure?.scope === scope ? operation.failure.message : undefined);
  const isEditingUnserved = permissions.state.status === "unavailable";
  const areNotesUnserved = notes.state.status === "unavailable";

  const clearNote = () => {
    setSelection(null);
    setNoteDraft("");
  };
  const save = (path: string, content: string) => {
    if (editFile.state.status !== "ready") return;
    const expected = editFile.state.data.sha256;
    void operation.press({ key: `save:${projectId}:${path}:${expected}:${content}`, scope: "save" }, async (operationId) => {
      await client.saveFile(projectId, { operation_id: operationId, path, expected_sha256: expected, content });
      setEditingPath(null);
      onSaved();
    });
  };
  const sendNote = (path: string) => {
    const text = noteDraft.trim();
    if (!selection || !text) return;
    const { line, end_line, head } = selection;
    void operation.press({ key: `note:${projectId}:${head}:${path}:${line}:${end_line}:${text}`, scope: "note" }, async (operationId) => {
      await client.addNote(projectId, { operation_id: operationId, path, line, end_line, head, text });
      clearNote();
      notes.reload();
    });
  };

  return {
    canEdit: permissions.state.status === "ready" && permissions.state.data.can_edit_files,
    boundary: isEditingUnserved || areNotesUnserved ? reviewBoundary(!isEditingUnserved, !areNotesUnserved) : null,
    failure: failureOf("note"),
    startEdit: setEditingPath,
    reset: () => {
      setEditingPath(null);
      clearNote();
    },
    edit: (path: string): EditControls | null =>
      editingPath === path
        ? {
            content: mapLoadable(editFile.state, (file) => file.content),
            isBusy,
            failure: failureOf("save"),
            onSave: (content) => save(path, content),
            onCancel: () => setEditingPath(null),
            onRetry: editFile.reload,
          }
        : null,
    notes: (path: string): NoteControls | undefined =>
      notes.state.status === "ready"
        ? {
            byLine: notesByLine(notes.state.data, path),
            selection,
            draft: noteDraft,
            isBusy,
            onOpen: (range) => setSelection({ ...range, head: selection ? selection.head : head }),
            onDraftChange: setNoteDraft,
            onCancel: clearNote,
            onSend: () => sendNote(path),
          }
        : undefined,
  };
}

import { useState } from "react";
import type { ProjectClient } from "../project-api";
import type { EditControls } from "../ui/git/change-detail";
import type { NoteControls } from "../ui/git/diff-lines";
import { mapLoadable } from "../ui/loadable";
import { useLoadable } from "../ui/use-loadable";
import { useOperationPress } from "../use-operation-press";
import { notesByLine, reviewBoundary } from "./git-model";

export function useGitReview(client: ProjectClient, projectId: string, head: string | null, onSaved: () => void) {
  const permissions = useLoadable((signal) => client.permissions(projectId, signal), `permissions:${projectId}`);
  const notes = useLoadable((signal) => client.notes(projectId, signal), `notes:${projectId}`);
  const operation = useOperationPress<"save" | "note">();
  const [editingPath, setEditingPath] = useState<string | null>(null);
  const editFile = useLoadable(editingPath === null ? null : (signal) => client.file(projectId, editingPath, signal), `edit:${editingPath ?? ""}`);
  const [noteLine, setNoteLine] = useState<number | null>(null);
  const [noteDraft, setNoteDraft] = useState("");
  const isBusy = operation.busy !== null;
  const failureOf = (scope: "save" | "note") => (operation.failure?.scope === scope ? operation.failure.message : undefined);
  const isEditingUnserved = permissions.state.status === "unavailable";
  const areNotesUnserved = notes.state.status === "unavailable";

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
    if (noteLine === null || !text) return;
    const line = noteLine;
    void operation.press({ key: `note:${projectId}:${path}:${line}:${text}`, scope: "note" }, async (operationId) => {
      await client.addNote(projectId, { operation_id: operationId, path, line, head, text });
      setNoteLine(null);
      setNoteDraft("");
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
      setNoteLine(null);
      setNoteDraft("");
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
            openLine: noteLine,
            draft: noteDraft,
            isBusy,
            onOpen: (line) => {
              setNoteLine(line);
              setNoteDraft("");
            },
            onDraftChange: setNoteDraft,
            onSend: () => sendNote(path),
          }
        : undefined,
  };
}

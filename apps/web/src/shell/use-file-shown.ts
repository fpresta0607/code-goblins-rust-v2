import { useEffect } from "react";
import { ApiError } from "../client";
import type { ProjectClient } from "../project-api";
import type { FileShown } from "../ui/files/file-types";
import type { Loadable } from "../ui/loadable";
import { useLoadable } from "../ui/use-loadable";
import { fileKind, fileRefusal } from "./files-model";

async function readShown(client: ProjectClient, projectId: string, path: string, signal: AbortSignal): Promise<FileShown> {
  const kind = fileKind(path);
  if (kind.kind === "other") return { kind: "note", text: "Not shown here" };
  try {
    if (kind.kind === "text") return { kind: "text", content: (await client.file(projectId, path, signal)).content };
    const picture = await client.picture(projectId, path, signal);
    return { kind: "picture", url: URL.createObjectURL(picture.blob), width: picture.width, height: picture.height };
  } catch (error) {
    const refusal = error instanceof ApiError ? fileRefusal(error.message) : null;
    if (refusal) return { kind: "note", text: refusal };
    throw error;
  }
}

export function useFileShown(client: ProjectClient, projectId: string, path: string | null): { state: Loadable<FileShown>; reload: () => void } {
  const { state, reload } = useLoadable(path === null ? null : (signal) => readShown(client, projectId, path, signal), `${projectId}:${path ?? ""}`);
  const pictureUrl = state.status === "ready" && state.data.kind === "picture" ? state.data.url : null;
  useEffect(
    () => () => {
      if (pictureUrl) URL.revokeObjectURL(pictureUrl);
    },
    [pictureUrl],
  );
  return { state, reload };
}

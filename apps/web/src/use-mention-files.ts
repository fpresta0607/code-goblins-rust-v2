import { useMemo } from "react";
import { createSettingsClient } from "./settings-api";
import type { ComposerMention } from "./ui/composer";
import { hasMentionStart } from "./ui/file-mentions";
import { ready } from "./ui/loadable";
import { useLoadable } from "./ui/use-loadable";

const NO_FILES: readonly string[] = [];

export function useMentionFiles(token: string, projectId: string | null, draft: string): Omit<ComposerMention, "goblins"> {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const load = projectId !== null && hasMentionStart(draft) ? (signal: AbortSignal) => client.projectFiles(projectId, signal) : null;
  const { state, reload } = useLoadable<readonly string[]>(load, projectId ?? "");
  return { files: projectId === null ? ready(NO_FILES) : state, onRetry: reload };
}

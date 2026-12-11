import { useState } from "react";
import type { ComposerPermission } from "../ui/permission-mode-picker";
import { errorMessage } from "../use-polled";
import type { ApprovalMode, Chat } from "../workspace-api";
import { useShell } from "./shell-context";

/** The picker for a conversation whose agent asks before it acts. A Plan chat only reads, so it has none. */
export function usePermissionMode(chat: Chat | undefined): { permission?: ComposerPermission; error: string } {
  const { api, refresh } = useShell();
  const [isBusy, setIsBusy] = useState(false);
  const [error, setError] = useState("");
  if (!chat?.permissions || chat.kind !== "acp" || chat.sandbox === "project_readonly") return { error };
  const { id } = chat;
  return {
    error,
    permission: {
      mode: chat.permissions.mode,
      isBusy,
      onChoose: (mode: ApprovalMode) => {
        setIsBusy(true);
        setError("");
        api
          .setPermissionMode(id, mode)
          .catch((failure: unknown) => setError(errorMessage(failure)))
          .finally(() => {
            setIsBusy(false);
            refresh();
          });
      },
    },
  };
}

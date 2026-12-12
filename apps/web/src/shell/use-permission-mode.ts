import { useState } from "react";
import type { ComposerPermission } from "../ui/permission-mode-picker";
import { errorMessage } from "../use-polled";
import type { ApprovalMode, Chat } from "../workspace-api";
import { useShell } from "./shell-context";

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
      hasApprovals: chat.permissions.allowed_in_chat.length > 0,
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

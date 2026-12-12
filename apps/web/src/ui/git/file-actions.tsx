import { useState } from "react";
import { displayGitPath } from "../../shell/git-model";
import { IconButton } from "../icon-button";
import { StateLine } from "../state-line";

type Action = "editor" | "reveal";
declare global {
  interface Window {
    __TAURI_INTERNALS__?: {
      invoke(command: "open_project_file", args: { projectId: string; path: string; action: Action }): Promise<void>;
      invoke(command: "check_app_update"): Promise<unknown>;
      invoke(command: "install_app_update", args: { version: string }): Promise<void>;
    };
  }
}

export function FileActions({ projectId, folder, path }: { projectId: string; folder: string; path: string }) {
  const [message, setMessage] = useState("");
  const [isBusy, setIsBusy] = useState(false);
  const desktop = window.__TAURI_INTERNALS__;
  const fullPath = `${folder.endsWith("/") ? folder : folder + "/"}${path}`;
  const displayed = displayGitPath(fullPath);
  if (!desktop && displayed !== fullPath) {
    return (
      <div className="grid min-w-0 gap-1 text-xs">
        <span className="font-mono text-muted wrap-anywhere">{displayed}</span>
        <StateLine kind="error" text="Path contains hidden characters" />
      </div>
    );
  }
  const open = async (action: Action) => {
    if (!desktop) return;
    setIsBusy(true);
    setMessage("");
    try {
      await desktop.invoke("open_project_file", { projectId, path, action });
    } catch (error) {
      setMessage(typeof error === "string" ? error : "File could not be opened");
    } finally {
      setIsBusy(false);
    }
  };
  return (
    <div className="flex min-w-0 flex-wrap items-center gap-1 text-xs text-muted">
      {desktop ? (
        <>
          <IconButton icon="external" label="Open in editor" disabled={isBusy} onClick={() => void open("editor")} />
          <IconButton icon="folder" label="Show in folder" disabled={isBusy} onClick={() => void open("reveal")} />
        </>
      ) : (
        <>
          <span className="min-w-0 flex-1 font-mono wrap-anywhere select-all">{fullPath}</span>
          <IconButton icon="copy" label="Copy path" onClick={async () => {
            try {
              await navigator.clipboard.writeText(fullPath);
              setMessage("Copied");
            } catch {
              setMessage("Not copied");
            }
          }} />
        </>
      )}
      {message && <StateLine kind={message === "Copied" ? "note" : "error"} text={message} />}
    </div>
  );
}

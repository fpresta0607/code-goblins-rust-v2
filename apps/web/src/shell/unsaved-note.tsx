import { useSyncExternalStore } from "react";
import { expiredSession } from "../owner-session";
import { TextButton } from "../ui/text-button";
import { describeCopy } from "./kept-preferences";
import { unsavedPreferences } from "./preferences";
import { LAUNCH_AGAIN_PATH } from "./session-closed";

export function UnsavedNote() {
  const choice = useSyncExternalStore(unsavedPreferences.subscribe, unsavedPreferences.conflict);
  if (choice) {
    return (
      <section role="alert" aria-label="Draft conflict" className="fixed right-2 bottom-2 left-2 z-20 ml-auto max-h-full max-w-md overflow-auto rounded-control bg-surface p-4 text-sm text-text shadow-lg">
        <h2 className="font-semibold">Two copies</h2>
        <p className="mt-2 break-words whitespace-pre-wrap">{describeCopy(choice.mine)}</p>
        <TextButton onClick={() => unsavedPreferences.resolve(choice, true)}>Keep mine</TextButton>
        <p className="mt-2 break-words whitespace-pre-wrap">{describeCopy(choice.saved)}</p>
        <TextButton onClick={() => unsavedPreferences.resolve(choice, false)}>Keep saved</TextButton>
      </section>
    );
  }
  const retry = () => {
    if (expiredSession() === "shell") window.location.assign(LAUNCH_AGAIN_PATH);
    else void unsavedPreferences.flush();
  };
  return (
    <div role="status" data-note="unsaved" className="fixed bottom-2 right-2 z-20 rounded-control bg-surface px-2 py-1 text-xs text-danger">
      Drafts and layout are not saved to the engine
      {expiredSession() === "browser" ? ". Run goblinsd open." : <TextButton onClick={retry}>Try again</TextButton>}
    </div>
  );
}

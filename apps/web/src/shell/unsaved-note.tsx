import { useSyncExternalStore } from "react";
import { TextButton } from "../ui/text-button";
import { describeCopy } from "./kept-preferences";
import { unsavedPreferences } from "./preferences";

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
  return (
    <div role="status" data-note="unsaved" className="fixed bottom-2 right-2 z-20 rounded-control bg-surface px-2 py-1 text-xs text-danger">
      Drafts and layout are not saved to the engine
      <TextButton onClick={() => void unsavedPreferences.flush()}>Try again</TextButton>
    </div>
  );
}

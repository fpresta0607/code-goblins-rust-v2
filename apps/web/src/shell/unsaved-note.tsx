export function UnsavedNote() {
  return (
    <p role="status" data-note="unsaved" className="fixed bottom-2 right-2 z-20 rounded-control bg-surface px-2 py-1 text-xs text-danger">
      Drafts and layout are not saved to the engine
    </p>
  );
}

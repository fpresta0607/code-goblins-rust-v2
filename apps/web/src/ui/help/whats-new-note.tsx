import { CardPager } from "../cards/card-pager";
import { Goblin } from "../goblin";
import { IconButton } from "../icon-button";
import { PixelHeading } from "../pixel-heading";
import { TextButton } from "../text-button";
import type { ReleaseNote } from "./help-content";

type WhatsNewNoteProps = {
  note: ReleaseNote;
  index: number;
  onIndexChange: (index: number) => void;
  onClose: () => void;
};

export function WhatsNewNote({ note, index, onIndexChange, onClose }: WhatsNewNoteProps) {
  const total = note.changes.length;
  const change = note.changes[index];
  const isLast = index === total - 1;
  return (
    <>
      <header className="flex flex-none items-center gap-3 px-6 pt-6 pb-4">
        <Goblin persona="ceo" state="idle" size="md" />
        <span className="grid min-w-0 flex-1 gap-1">
          <PixelHeading as="h2">What's new</PixelHeading>
          <span className="text-sm text-muted">Goblins {note.version}</span>
        </span>
        <IconButton icon="close" label="Close" onClick={onClose} />
      </header>
      <section aria-live="polite" className="grid min-h-0 flex-1 content-start gap-2 overflow-y-auto px-6 pb-4">
        <h3 className="text-lg font-semibold">{change.title}</h3>
        <p className="text-md">{change.line}</p>
      </section>
      <footer className="flex flex-none items-center gap-1 px-6 pb-6">
        {total > 1 && <CardPager index={index} total={total} onChange={onIndexChange} />}
        <span className="flex-1" />
        <TextButton onClick={isLast ? onClose : () => onIndexChange(index + 1)}>{isLast ? "Done" : "Next"}</TextButton>
      </footer>
    </>
  );
}

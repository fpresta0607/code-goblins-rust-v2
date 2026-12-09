import { Goblin } from "../goblin";
import { IconButton } from "../icon-button";
import { PixelHeading } from "../pixel-heading";
import type { ReleaseNote } from "./help-content";

type WhatsNewNoteProps = {
  note: ReleaseNote;
  onClose: () => void;
};

export function WhatsNewNote({ note, onClose }: WhatsNewNoteProps) {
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
      <ul className="grid min-h-0 flex-1 content-start gap-3 overflow-y-auto px-6 pb-6 text-md">
        {note.lines.map((line) => (
          <li key={line}>{line}</li>
        ))}
      </ul>
    </>
  );
}

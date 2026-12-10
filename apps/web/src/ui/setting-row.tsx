import type { ReactNode } from "react";
import { IconButton } from "./icon-button";

type SettingRowProps = {
  /** Names the row, so a search can bring it into view. */
  id: string;
  name: string;
  /** What the setting does, in one short line. */
  line: string;
  /** Set once the setting differs from its default. */
  onReset?: () => void;
  /** The control, on the right. */
  children: ReactNode;
};

/** One setting: its name, what it does, its control, and a way back to the default once changed. */
export function SettingRow({ id, name, line, onReset, children }: SettingRowProps) {
  return (
    <div role="group" aria-label={name} data-setting={id} className="flex flex-wrap items-center gap-x-4 gap-y-2 py-2">
      <div className="min-w-0 flex-1 basis-40">
        <p className="leading-snug font-semibold">{name}</p>
        <p className="text-xs text-muted">{line}</p>
      </div>
      <div className="ml-auto flex max-w-full min-w-0 flex-none items-center gap-1">
        {onReset && <IconButton icon="undo" label={`Reset ${name}`} onClick={onReset} />}
        {children}
      </div>
    </div>
  );
}

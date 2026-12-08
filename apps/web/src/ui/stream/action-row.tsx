import type { ReactNode } from "react";
import { Icon, type IconName } from "../../Icon";
import { joinClasses } from "../join-classes";

export const ACTION_ROW_CLASSES = "flex w-full items-center gap-2 rounded-control px-2 py-1 text-left";

export function actionRowClasses(isOpen: boolean): string {
  return joinClasses(ACTION_ROW_CLASSES, "transition-colors hover:bg-tint motion-reduce:transition-none", isOpen && "bg-tint");
}

type ActionRowProps = {
  icon: IconName;
  verb: string;
  target: string;
  note?: ReactNode;
  isOpen?: boolean;
  children?: ReactNode;
  onToggle?: () => void;
};

export function ActionRow({ icon, verb, target, note, isOpen = false, children, onToggle }: ActionRowProps) {
  const row = (
    <>
      <Icon name={icon} className="text-muted" />
      <span className="font-semibold">{verb}</span>
      <span className="min-w-0 font-mono text-xs leading-relaxed wrap-anywhere text-muted">{target}</span>
      {note && <span className="ml-auto flex gap-2 pl-2 font-mono text-xs leading-relaxed text-muted">{note}</span>}
    </>
  );
  // A row with nothing behind it is not a control.
  if (!onToggle) return <div className={ACTION_ROW_CLASSES}>{row}</div>;
  return (
    <div className="grid grid-cols-1 gap-1">
      <button type="button" aria-expanded={isOpen} onClick={onToggle} className={actionRowClasses(isOpen)}>
        {row}
      </button>
      {isOpen && children && <div className="ml-6 grid grid-cols-1 gap-1">{children}</div>}
    </div>
  );
}

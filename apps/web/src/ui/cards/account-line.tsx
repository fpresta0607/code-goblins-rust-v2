import type { HTMLAttributes, ReactNode } from "react";
import { HarnessMark } from "../harness-mark";
import { joinClasses } from "../join-classes";

type AccountLineProps = Pick<HTMLAttributes<HTMLElement>, "data-feature"> & {
  name: ReactNode;
  detail?: ReactNode;
  children?: ReactNode;
  /** Makes the whole line one button. Its children must then not be controls. */
  onSelect?: () => void;
  /** Set on a line that opens what is beneath it. */
  isOpen?: boolean;
  autoFocus?: boolean;
} & ({ harness: string; lead?: never } | { lead: ReactNode; harness?: never });

const LINE_CLASSES = "flex min-h-control-lg items-center gap-3";

export function AccountLine({ harness, lead, name, detail, children, onSelect, isOpen, autoFocus, "data-feature": feature }: AccountLineProps) {
  const content = (
    <>
      {harness === undefined ? lead : <HarnessMark harness={harness} className="mx-1 size-icon-lg" />}
      <span className="min-w-0">
        <span className="block leading-snug font-semibold wrap-anywhere">{name}</span>
        {detail && <span className="block text-xs text-muted">{detail}</span>}
      </span>
      <span className="flex-1" />
      {children}
    </>
  );
  if (!onSelect) return <div className={LINE_CLASSES}>{content}</div>;
  return (
    <button
      type="button"
      data-feature={feature}
      onClick={onSelect}
      autoFocus={autoFocus}
      aria-expanded={isOpen}
      className={joinClasses(LINE_CLASSES, "-mx-2 rounded-control px-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none", isOpen && "bg-tint")}
    >
      {content}
    </button>
  );
}

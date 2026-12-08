import type { ReactNode } from "react";
import { ProviderLogo } from "../provider-logo";
import { ACTION_ROW_CLASSES, actionRowClasses } from "./action-row";

type ConnectorRowProps = {
  provider: string;
  name: string;
  tool: string;
  duration?: string;
  isFailed?: boolean;
  /** Set on a row that opens what the call returned beneath it. */
  isOpen?: boolean;
  children?: ReactNode;
  onOpen?: () => void;
};

export function ConnectorRow({ provider, name, tool, duration, isFailed = false, isOpen, children, onOpen }: ConnectorRowProps) {
  const row = (
    <>
      <ProviderLogo provider={provider} />
      <span className="font-semibold">{name}</span>
      <span className="min-w-0 text-muted">{tool}</span>
      {(duration || isFailed) && (
        <span className="ml-auto flex gap-2 pl-2 font-mono text-xs leading-relaxed text-muted">
          {isFailed && <span className="text-danger">failed</span>}
          {duration}
        </span>
      )}
    </>
  );
  // A row with nothing behind it is not a control.
  if (!onOpen) return <div className={ACTION_ROW_CLASSES}>{row}</div>;
  return (
    <div className="grid grid-cols-1 gap-1">
      <button type="button" aria-expanded={isOpen} onClick={onOpen} className={actionRowClasses(isOpen ?? false)}>
        {row}
      </button>
      {isOpen && children && <div className="ml-6 grid grid-cols-1 gap-1">{children}</div>}
    </div>
  );
}

import { ProviderLogo } from "../provider-logo";
import { actionRowClasses } from "./action-row";

type ConnectorRowProps = {
  provider: string;
  name: string;
  tool: string;
  duration?: string;
  isFailed?: boolean;
  onOpen?: () => void;
};

export function ConnectorRow({ provider, name, tool, duration, isFailed = false, onOpen }: ConnectorRowProps) {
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
  if (!onOpen) return <div className="flex w-full items-center gap-2 rounded-control px-2 py-1 text-left">{row}</div>;
  return (
    <button type="button" onClick={onOpen} className={actionRowClasses(false)}>
      {row}
    </button>
  );
}

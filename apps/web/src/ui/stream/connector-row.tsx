import { ProviderLogo } from "../provider-logo";
import { actionRowClasses } from "./action-row";

type ConnectorRowProps = {
  provider: string;
  name: string;
  tool: string;
  duration?: string;
  onOpen: () => void;
};

export function ConnectorRow({ provider, name, tool, duration, onOpen }: ConnectorRowProps) {
  return (
    <button type="button" onClick={onOpen} className={actionRowClasses(false)}>
      <ProviderLogo provider={provider} />
      <span className="font-semibold">{name}</span>
      <span className="min-w-0 text-muted">{tool}</span>
      {duration && <span className="ml-auto pl-2 font-mono text-xs leading-relaxed text-muted">{duration}</span>}
    </button>
  );
}

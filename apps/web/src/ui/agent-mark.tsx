import { HarnessMark } from "./harness-mark";
import { MaskedMark } from "./masked-mark";

type AgentMarkProps = { id: string; iconUrl?: string; className?: string };

/** An agent's or connector's own icon, drawn in the text color, or the mark its identifier names. */
export function AgentMark({ id, iconUrl, className }: AgentMarkProps) {
  if (!iconUrl) return <HarnessMark harness={id} className={className} />;
  return <MaskedMark url={encodeURI(iconUrl)} className={className} />;
}

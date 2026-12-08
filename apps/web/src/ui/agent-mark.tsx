import { HarnessMark } from "./harness-mark";
import { joinClasses } from "./join-classes";

type AgentMarkProps = { id: string; iconUrl?: string; className?: string };

/** An agent's or connector's own icon, drawn in the text color, or the mark its identifier names. */
export function AgentMark({ id, iconUrl, className }: AgentMarkProps) {
  if (!iconUrl) return <HarnessMark harness={id} className={className} />;
  const mask = `url("${encodeURI(iconUrl)}")`;
  return (
    <span
      aria-hidden="true"
      className={joinClasses("inline-block flex-none bg-current mask-contain mask-center mask-no-repeat", className ?? "size-icon-md")}
      style={{ maskImage: mask, WebkitMaskImage: mask }}
    />
  );
}

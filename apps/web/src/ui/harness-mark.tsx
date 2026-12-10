import { agentKey, providerKey } from "../design-system/provider-identity";
import { joinClasses } from "./join-classes";
import { MaskedMark } from "./masked-mark";
import { ProviderLogo } from "./provider-logo";

const AGENT_MARKS = import.meta.glob<string>("../design-system/art/agents/*.svg", { eager: true, query: "?url", import: "default" });

/** An agent's own logo, the service's mark where the harness is a service, and otherwise its first letter. */
export function HarnessMark({ harness, className }: { harness: string; className?: string }) {
  const key = agentKey(harness);
  const art = AGENT_MARKS[`../design-system/art/agents/${key}.svg`];
  if (art) return <MaskedMark url={art} mark={key} className={className} />;
  if (providerKey(harness)) return <ProviderLogo provider={harness} className={className} />;
  return (
    <span aria-hidden="true" data-mark="letter" className={joinClasses("inline-grid flex-none place-items-center text-xs leading-none font-semibold uppercase", className ?? "size-icon-md")}>
      {harness.charAt(0)}
    </span>
  );
}

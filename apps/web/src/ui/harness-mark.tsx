import { Icon, type IconName } from "../Icon";
import { ProviderLogo } from "./provider-logo";

const DRAWN_MARKS: Readonly<Record<string, IconName>> = { pi: "pi" };

export function harnessIcon(harness: string): IconName | undefined {
  return DRAWN_MARKS[harness];
}

export function HarnessMark({ harness, className }: { harness: string; className?: string }) {
  const icon = harnessIcon(harness);
  return icon ? <Icon name={icon} className={className} /> : <ProviderLogo provider={harness} className={className} />;
}

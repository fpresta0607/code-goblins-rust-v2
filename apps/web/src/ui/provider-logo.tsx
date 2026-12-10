import { Icon } from "../Icon";
import { providerKey } from "../design-system/provider-identity";
import { MaskedMark } from "./masked-mark";

const LOGOS = import.meta.glob<string>("../design-system/art/providers/*.svg", { eager: true, query: "?url", import: "default" });

export function ProviderLogo({ provider, className }: { provider: string; className?: string }) {
  const key = providerKey(provider);
  if (!key) return <Icon name="plug" className={className} />;
  return <MaskedMark url={LOGOS[`../design-system/art/providers/${key}.svg`]} className={className} />;
}

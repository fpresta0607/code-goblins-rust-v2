import { Icon } from "../Icon";
import { providerKey } from "../design-system/provider-identity";
import { joinClasses } from "./join-classes";

const LOGOS = import.meta.glob<string>("../design-system/art/providers/*.svg", { eager: true, query: "?url", import: "default" });

export function ProviderLogo({ provider, className }: { provider: string; className?: string }) {
  const key = providerKey(provider);
  if (!key) return <Icon name="plug" className={className} />;
  const mask = `url("${LOGOS[`../design-system/art/providers/${key}.svg`]}")`;
  return (
    <span
      aria-hidden="true"
      className={joinClasses("inline-block flex-none bg-current mask-contain mask-center mask-no-repeat", className ?? "size-icon-md")}
      style={{ maskImage: mask, WebkitMaskImage: mask }}
    />
  );
}

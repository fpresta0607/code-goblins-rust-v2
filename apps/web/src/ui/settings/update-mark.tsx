import { Icon, type IconName } from "../../Icon";
import appIcon from "../../assets/roster/brand/app-icon-192.png";
import type { PendingUpdate } from "../../settings-api";
import { AgentMark } from "../agent-mark";
import { joinClasses } from "../join-classes";

type UpdateKind = PendingUpdate["kind"];

/** Kinds that are not a service with a logo of its own. */
const KIND_ICONS: Readonly<Partial<Record<UpdateKind, IconName>>> = { terminal_service: "terminal", browser: "globe" };

type UpdateMarkProps = { kind: UpdateKind; id: string; iconUrl?: string; className?: string };

/** The mark of a part Goblins installed: the app's icon, the part's own icon, or the logo its identifier names. */
export function UpdateMark({ kind, id, iconUrl, className = "mx-1 size-icon-lg" }: UpdateMarkProps) {
  if (kind === "app") return <img src={appIcon} alt="" className={joinClasses("flex-none", className)} />;
  const icon = iconUrl ? undefined : KIND_ICONS[kind];
  if (icon) return <Icon name={icon} className={joinClasses("text-muted", className)} />;
  return <AgentMark id={id} iconUrl={iconUrl} className={className} />;
}

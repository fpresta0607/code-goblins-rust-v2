import type { ReactNode } from "react";
import { Icon } from "../../Icon";
import { Goblin } from "../goblin";
import type { ActingView } from "./browser-types";

type ActingLineProps = {
  acting: ActingView;
  action: ReactNode;
};

export function ActingLine({ acting, action }: ActingLineProps) {
  const { lead } = acting;
  return (
    <div className="flex flex-none items-center gap-3 px-4 py-2">
      {lead.kind === "goblin" ? <Goblin persona={lead.persona} state={lead.state} size="sm" /> : <Icon name={lead.icon} className="mx-1 flex-none text-muted" />}
      <p className="min-w-0 flex-1 leading-snug">
        <span className="block font-semibold wrap-anywhere">{acting.text}</span>
        {acting.detail && <span className="block text-xs text-muted wrap-anywhere">{acting.detail}</span>}
      </p>
      {action}
    </div>
  );
}

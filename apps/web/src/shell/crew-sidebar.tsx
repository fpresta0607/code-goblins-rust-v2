import { CommandCenterButton } from "../ui/command-center-button";
import { CrewRow } from "../ui/crew-row";
import type { GoblinState } from "../ui/goblin-art";
import { IconButton } from "../ui/icon-button";
import { joinClasses } from "../ui/join-classes";
import { NavRow } from "../ui/nav-row";
import { Wordmark } from "../ui/wordmark";
import { AwayRow } from "./away-row";
import { CrewDetail } from "./crew-detail";
import { crewLabel } from "./crew-model";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";

type CrewSidebarProps = {
  isCollapsed: boolean;
  ceoState: GoblinState;
  ceoDetail: string;
  isCeoOpen: boolean;
  crewStatus: string | null;
  onToggleCollapsed: () => void;
  onNewQuest: () => void;
  onOpenCeo: () => void;
};

/** The crew: the CEO pinned on top, then one plain row per goblin. It collapses to a column of faces. */
export function CrewSidebar({ isCollapsed, ceoState, ceoDetail, isCeoOpen, crewStatus, onToggleCollapsed, onNewQuest, onOpenCeo }: CrewSidebarProps) {
  const { crew, waitingCount, tiles, openGoblin, openCommandCenter, openSettings } = useShell();
  const openChatIds = tiles.tiles.flatMap((tile) => (tile.content.kind === "goblin" ? [tile.content.chatId] : []));
  return (
    <aside aria-label="Crew" data-feature="crew-sidebar" className={joinClasses("flex h-full min-h-0 min-w-0 flex-col gap-1 border-r border-divider bg-sunk", isCollapsed ? "items-center py-3" : "p-3")}>
      {window.goblinsDesktop ? (
        <IconButton icon="sidebar" label={isCollapsed ? "Expand sidebar" : "Collapse sidebar"} aria-expanded={!isCollapsed} onClick={onToggleCollapsed} />
      ) : (
        <Wordmark isCollapsed={isCollapsed} data-feature="sidebar-wordmark" onToggle={onToggleCollapsed} />
      )}
      <NavRow icon="plus" label="New quest" isCollapsed={isCollapsed} data-feature="sidebar-new-quest" onClick={onNewQuest} />
      <NavRow icon="search" label="Search" hint="Ctrl K" isCollapsed={isCollapsed} data-feature="sidebar-search" onClick={() => tiles.openLauncher(null)} />
      <CommandCenterButton count={waitingCount} isCollapsed={isCollapsed} data-feature="sidebar-command-center" onClick={openCommandCenter} />
      <div className="mt-4 grid min-h-0 grid-cols-1 content-start gap-1 self-stretch overflow-auto">
        <CrewRow persona="ceo" state={ceoState} title="CEO" detail={ceoDetail} isOpen={isCeoOpen} isCollapsed={isCollapsed} data-feature="sidebar-ceo" onSelect={onOpenCeo} />
        {crew.map((member) => {
          const { chatId, questId } = member;
          const open = chatId !== null ? () => openGoblin(chatId) : questId !== null ? () => tiles.open({ kind: "quests", questId }) : undefined;
          return (
            <CrewRow
              key={member.id}
              data-feature="sidebar-goblin"
              persona={member.persona}
              state={member.state}
              title={member.title}
              label={crewLabel(member)}
              detail={<CrewDetail member={member} />}
              isOpen={chatId !== null && openChatIds.includes(chatId)}
              isCollapsed={isCollapsed}
              onSelect={open}
            />
          );
        })}
        {!isCollapsed && crewStatus && <StatusLine text={crewStatus} className="px-2 pt-2" />}
      </div>
      <div className="mt-auto grid gap-1">
        <AwayRow isCollapsed={isCollapsed} data-feature="sidebar-away" />
        <NavRow icon="settings" label="Settings" isCollapsed={isCollapsed} data-feature="sidebar-settings" onClick={() => openSettings()} />
      </div>
    </aside>
  );
}

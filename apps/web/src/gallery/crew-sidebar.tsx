import { CommandCenterButton } from "../ui/command-center-button";
import { joinClasses } from "../ui/join-classes";
import { NavRow } from "../ui/nav-row";
import { Wordmark } from "../ui/wordmark";
import { CrewFixtureRow } from "./crew-fixture-row";
import { CEO_CREW, CREW, noop, type CrewFixture } from "./fixtures";

type CrewSidebarProps = {
  ceo?: CrewFixture;
  openIds: readonly string[];
  commandCenterCount: number;
  isCollapsed?: boolean;
};

export function CrewSidebar({ ceo = CEO_CREW, openIds, commandCenterCount, isCollapsed = false }: CrewSidebarProps) {
  return (
    <aside aria-label="Crew" className={joinClasses("flex min-w-0 flex-col gap-1 border-r border-divider bg-sunk", isCollapsed ? "items-center px-1 py-3" : "p-3")}>
      <Wordmark isCollapsed={isCollapsed} />
      <NavRow icon="plus" label="New quest" isCollapsed={isCollapsed} onClick={noop} />
      <NavRow icon="search" label="Search" hint="Ctrl K" isCollapsed={isCollapsed} onClick={noop} />
      <CommandCenterButton data-feature="sidebar-command-center" count={commandCenterCount} isCollapsed={isCollapsed} onClick={noop} />
      <div className="mt-4 grid gap-1">
        {[ceo, ...CREW].map((crew) => (
          <CrewFixtureRow key={crew.id} crew={crew} isOpen={openIds.includes(crew.id)} isCollapsed={isCollapsed} />
        ))}
      </div>
      <div className="mt-auto grid gap-1">
        <NavRow data-feature="sidebar-away" icon="moon" label="Away" isCollapsed={isCollapsed} aria-pressed={false} onClick={noop} />
        <NavRow icon="settings" label="Settings" isCollapsed={isCollapsed} onClick={noop} />
      </div>
    </aside>
  );
}

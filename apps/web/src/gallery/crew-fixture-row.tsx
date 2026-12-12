import { CrewRow } from "../ui/crew-row";
import { GoblinMeta } from "../ui/goblin-meta";
import { noop, type CrewFixture } from "./fixtures";

type CrewFixtureRowProps = { crew: CrewFixture; isOpen?: boolean; isCollapsed?: boolean };

export function CrewFixtureRow({ crew, isOpen = false, isCollapsed = false }: CrewFixtureRowProps) {
  const detail =
    crew.goblinName && crew.repository && crew.harness ? (
      <GoblinMeta goblinName={crew.goblinName} repository={crew.repository} harness={crew.harness} />
    ) : (
      crew.detail
    );
  return (
    <CrewRow
      data-feature={crew.id === "ceo" ? "sidebar-ceo" : "sidebar-goblin"}
      hasQuest={crew.id !== "ceo"}
      persona={crew.persona}
      state={crew.state}
      title={crew.title}
      detail={detail}
      isOpen={isOpen}
      isCollapsed={isCollapsed}
      isLive={crew.isLive}
      onSelect={noop}
    />
  );
}

import { useMemo } from "react";
import { CrewFace } from "../ui/crew-face";
import { CrewGrid } from "../ui/crew-grid";
import { emptyPanel } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { Goblin } from "../ui/goblin";
import { crewLabel, crewSquares, nameOrRole } from "./crew-model";
import { useShell } from "./shell-context";
import { latestFaces } from "./shows-model";
import { SquarePicture } from "./square-picture";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";

export function CrewTile({ tileId }: { tileId: string }) {
  const { crew, chats, shows, isPhone, isFresh, tiles, openGoblin, newQuest } = useShell();
  const faces = useMemo(() => latestFaces(shows?.shows ?? []), [shows]);
  const squares = crewSquares(crew, chats, faces);
  return (
    <TileFrame tileId={tileId} data-feature="crew" lead={<Goblin persona="general" state="idle" size="sm" />} name="Crew" detail={squares.length > 0 ? `${squares.length} goblins` : undefined}>
      {squares.length === 0 ? (
        isFresh ? (
          <EmptyState {...emptyPanel("crew", { "new-quest": newQuest })} onBack={tiles.backFrom(tileId)} />
        ) : (
          <StatusLine text="Looking for the crew" className="p-4" />
        )
      ) : (
        <div className="p-4">
          <CrewGrid
            label="Crew"
            isPhone={isPhone}
            squares={squares.map(({ member, face, step }) => {
              const { chatId, questId } = member;
              const portrait = <Goblin persona={member.persona} state={member.state} size="lg" />;
              return {
                id: member.id,
                persona: member.persona,
                state: member.state,
                title: member.title,
                goblinName: nameOrRole(member),
                step,
                label: crewLabel(member),
                face: face && (face.kind === "picture" ? <SquarePicture picture={face.picture} alt={member.title} fallback={portrait} /> : <CrewFace face={face} />),
                onOpen: () => (chatId !== null ? openGoblin(chatId) : tiles.open({ kind: "quests", questId })),
              };
            })}
          />
        </div>
      )}
    </TileFrame>
  );
}

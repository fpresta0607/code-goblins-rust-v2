import { useMemo } from "react";
import { CrewGrid } from "../ui/crew-grid";
import { Goblin } from "../ui/goblin";
import { crewLabel, crewSquares, nameOrRole } from "./crew-model";
import { useShell } from "./shell-context";
import { latestPictures } from "./shows-model";
import { SquarePicture } from "./square-picture";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";

export function CrewTile({ tileId }: { tileId: string }) {
  const { crew, chats, shows, isPhone, isFresh, tiles, openGoblin } = useShell();
  const pictures = useMemo(() => latestPictures(shows?.shows ?? []), [shows]);
  const squares = crewSquares(crew, chats, pictures);
  return (
    <TileFrame tileId={tileId} data-feature="crew" lead={<Goblin persona="general" state="idle" size="sm" />} name="Crew" detail={squares.length > 0 ? `${squares.length} goblins` : undefined}>
      {squares.length === 0 ? (
        <StatusLine text={isFresh ? "No goblins at work" : "Looking for the crew"} className="p-4" />
      ) : (
        <div className="p-4">
          <CrewGrid
            label="Crew"
            isPhone={isPhone}
            squares={squares.map(({ member, picture, step }) => {
              const { chatId, questId } = member;
              return {
                id: member.id,
                persona: member.persona,
                state: member.state,
                title: member.title,
                goblinName: nameOrRole(member),
                step,
                label: crewLabel(member),
                picture: picture && <SquarePicture picture={picture} alt={member.title} fallback={<Goblin persona={member.persona} state={member.state} size="lg" />} />,
                onOpen: () => (chatId !== null ? openGoblin(chatId) : tiles.open({ kind: "quests", questId })),
              };
            })}
          />
        </div>
      )}
    </TileFrame>
  );
}

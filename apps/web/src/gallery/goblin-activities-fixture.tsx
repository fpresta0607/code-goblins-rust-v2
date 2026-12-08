import { useState } from "react";
import { GOBLIN_ACTIVITIES } from "../ui/sprite-layout";
import { WorkingGoblin } from "../ui/stream/working-goblin";
import { TextButton } from "../ui/text-button";

/** Every activity of the working goblin at both sizes. Replay starts each loop again, for the two that play once. */
export function GoblinActivitiesFixture({ isStill = false }: { isStill?: boolean }) {
  const [round, setRound] = useState(0);
  return (
    <div role="group" aria-label={isStill ? "Goblin stills" : "Goblin loops"} className="grid justify-items-start gap-3">
      <ul key={round} className="flex flex-wrap gap-x-2 gap-y-3">
        {GOBLIN_ACTIVITIES.map((activity) => (
          <li key={activity} className="grid w-portrait-lg justify-items-center gap-2 text-xs text-muted">
            <WorkingGoblin activity={activity} isLarge isStill={isStill} label={activity} />
            <WorkingGoblin activity={activity} isStill={isStill} />
            {activity}
          </li>
        ))}
      </ul>
      {!isStill && <TextButton onClick={() => setRound((current) => current + 1)}>Replay</TextButton>}
    </div>
  );
}

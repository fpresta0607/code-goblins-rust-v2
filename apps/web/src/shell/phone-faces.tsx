import { Goblin } from "../ui/goblin";
import { StateMark } from "../ui/state-mark";
import { crewLabel } from "./crew-model";
import { useShell } from "./shell-context";

const FACE_CLASSES = "relative grid flex-none place-items-center rounded-surface bg-surface/80 p-2";

/** The crew as a row of faces on the phone's Home. A face opens that goblin's session. */
export function PhoneFaces() {
  const { crew, openGoblin } = useShell();
  const goblins = crew.flatMap((member) => (member.chatId === null ? [] : [{ ...member, chatId: member.chatId }]));
  if (goblins.length === 0) return null;
  return (
    <div data-feature="crew-faces" className="flex flex-none justify-center-safe gap-2 overflow-x-auto px-3 pb-2">
      {goblins.map((member) => (
        <button data-tour-quest={member.questId ? "" : undefined} key={member.id} type="button" aria-label={crewLabel(member)} onClick={() => openGoblin(member.chatId)} className={FACE_CLASSES}>
          <Goblin persona={member.persona} state={member.state} size="md" />
          <span className="absolute right-1 bottom-1">
            <StateMark state={member.state} />
          </span>
        </button>
      ))}
    </div>
  );
}

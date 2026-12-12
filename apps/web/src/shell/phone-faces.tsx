import { Goblin } from "../ui/goblin";
import type { GoblinState } from "../ui/goblin-art";
import { StateMark } from "../ui/state-mark";
import { crewLabel } from "./crew-model";
import { useShell } from "./shell-context";

type PhoneFacesProps = {
  ceoState: GoblinState;
  hasCeoConversation: boolean;
  onOpenCeo: () => void;
};

const FACE_CLASSES = "relative grid flex-none place-items-center rounded-surface bg-surface/80 p-2";

/** The crew as a row of faces on the phone's Home. A face opens that goblin's session. */
export function PhoneFaces({ ceoState, hasCeoConversation, onOpenCeo }: PhoneFacesProps) {
  const { crew, openGoblin } = useShell();
  const goblins = crew.flatMap((member) => (member.chatId === null ? [] : [{ ...member, chatId: member.chatId }]));
  if (!hasCeoConversation && goblins.length === 0) return null;
  return (
    <div data-feature="crew-faces" className="flex flex-wrap justify-center gap-2">
      {hasCeoConversation && (
        <button type="button" aria-label="CEO, conversation" title="CEO, conversation" onClick={onOpenCeo} className={FACE_CLASSES}>
          <Goblin persona="ceo" state={ceoState} size="md" />
          <span className="absolute right-1 bottom-1">
            <StateMark state={ceoState} />
          </span>
        </button>
      )}
      {goblins.map((member) => (
        <button key={member.id} type="button" aria-label={crewLabel(member)} title={crewLabel(member)} onClick={() => openGoblin(member.chatId)} className={FACE_CLASSES}>
          <Goblin persona={member.persona} state={member.state} size="md" />
          <span className="absolute right-1 bottom-1">
            <StateMark state={member.state} />
          </span>
        </button>
      ))}
    </div>
  );
}

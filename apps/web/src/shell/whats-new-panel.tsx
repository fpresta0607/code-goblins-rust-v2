import { WhatsNewNote } from "../ui/help/whats-new-note";
import { PanelDialog } from "../ui/panel-dialog";
import { useShell } from "./shell-context";

export function WhatsNewPanel() {
  const { whatsNew, away, isPhone } = useShell();
  if (!whatsNew.isOpen || !whatsNew.note || away.report !== null) return null;
  return (
    <PanelDialog label="What's new" isFullScreen={isPhone} data-feature="whats-new" onClose={whatsNew.close}>
      <WhatsNewNote note={whatsNew.note} onClose={whatsNew.close} />
    </PanelDialog>
  );
}

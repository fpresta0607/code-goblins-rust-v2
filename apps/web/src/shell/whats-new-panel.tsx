import { useEffect } from "react";
import { pagerKeyTarget } from "../ui/card-pager";
import { notePages } from "../ui/help/release-note";
import { WhatsNewNote } from "../ui/help/whats-new-note";
import { PanelDialog } from "../ui/panel-dialog";
import { useShell } from "./shell-context";

export function WhatsNewPanel() {
  const { whatsNew, away, isPhone } = useShell();
  const { note, index, showChange } = whatsNew;
  const isShown = whatsNew.isOpen && note !== null && away.report === null;
  useEffect(() => {
    if (!isShown) return;
    const onKeyDown = (event: KeyboardEvent) => {
      const target = pagerKeyTarget(event, index, notePages(note));
      if (target === null) return;
      event.preventDefault();
      showChange(target);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isShown, note, index, showChange]);
  if (!isShown) return null;
  return (
    <PanelDialog label="What's new" isFullScreen={isPhone} data-feature="whats-new" onClose={whatsNew.close}>
      <WhatsNewNote note={note} index={index} onIndexChange={showChange} onClose={whatsNew.close} />
    </PanelDialog>
  );
}

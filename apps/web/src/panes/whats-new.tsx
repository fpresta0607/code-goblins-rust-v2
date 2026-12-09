import { useEffect, useRef, useState } from "react";
import { GoblinPortrait, type GoblinRole } from "../GoblinArt";
import { Icon, type IconName } from "../Icon";
import { WorkshopBanner } from "../WorkshopUI";
import { IconButton } from "./shared";

const chapters: {title: string; detail: string; example: string; role: GoblinRole; icon: IconName; tone: string}[] = [
  { title: "Build your own workspace", detail: "Open a blank tile, then choose the tool you need. Dock, resize or switch views without stopping a session.", example: "Add tile → choose Chat, Terminal or Files", role: "builder", icon: "arrange", tone: "jade" },
  { title: "Meet the live crew", detail: "Recognizable Goblin portraits identify conversation roles. Provider labels and actual connection state stay visible.", example: "Live crew → select a conversation", role: "planner", icon: "comment", tone: "sky" },
  { title: "Decisions, not distractions", detail: "The Command Center surfaces unresolved questions and scoped approvals. A decision does not certify execution or publication.", example: "Command Center → inspect the request", role: "ceo", icon: "command-center", tone: "gold" },
  { title: "Your workshop, your rules", detail: "Use the shared setup and settings panels to inspect real configuration. Switch between Arcade and Minimal appearance.", example: "Settings → Appearance", role: "tester", icon: "settings", tone: "lavender" },
];

/** Manual candidate tour, not a release feed or an update installer. */
export function WhatsNewDialog({close}: {close: () => void}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const next = useRef<HTMLButtonElement>(null);
  const [at, setAt] = useState(0);
  const [back, setBack] = useState(false);
  const chapter = chapters[at];
  const last = at === chapters.length - 1;
  useEffect(() => {
    const element = dialog.current;
    const source = document.activeElement;
    element?.showModal();
    next.current?.focus();
    return () => {
      if (element?.open) element.close();
      if (source instanceof HTMLElement && source.isConnected && source.getClientRects().length) source.focus();
    };
  }, []);
  const go = (position: number) => {
    if (position < 0 || position >= chapters.length || position === at) return;
    setBack(position < at);
    setAt(position);
  };
  return <dialog ref={dialog} className="project-dialog arcade-whats-new" aria-labelledby="whats-new-title"
    onCancel={event => { event.preventDefault(); close(); }}
    onKeyDown={event => {
      if (event.key === "ArrowLeft") { event.preventDefault(); go(at - 1); }
      if (event.key === "ArrowRight") { event.preventDefault(); go(at + 1); }
    }}>
    <WorkshopBanner id="whats-new-title" chapter="Workshop journal · V2 preview"
      title="What's new in V2" description="Explore the development candidate. This is not a production release or update offer."
      role="finisher" actions={<IconButton icon="close" title="Close What's New" onClick={close} />} />
    <article key={at} className={"arcade-release-card" + (back ? " is-back" : "")} data-tone={chapter.tone}>
      <div className="arcade-release-art" aria-hidden="true"><GoblinPortrait role={chapter.role} /><span><Icon name={chapter.icon} /></span></div>
      <div className="arcade-release-copy"><small>Chapter {String(at + 1).padStart(2, "0")}</small><h3>{chapter.title}</h3><p>{chapter.detail}</p>
        <div className="arcade-release-example"><Icon name={chapter.icon} />{chapter.example}</div>
      </div>
    </article>
    <footer className="arcade-release-footer">
      <p role="status" className="muted small">Chapter {at + 1} of {chapters.length}: {chapter.title}</p>
      <div className="arcade-release-steps" aria-hidden="true">{chapters.map((_, index) => <span key={index} data-current={index === at} />)}</div>
      <div className="inline-actions"><button className="arcade-keycap" disabled={at === 0} onClick={() => go(at - 1)}>Back</button><button ref={next} className="arcade-keycap primary" onClick={() => last ? close() : go(at + 1)}>{last ? "Done" : "Next"}</button></div>
    </footer>
  </dialog>;
}

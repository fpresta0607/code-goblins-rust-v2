import { useEffect, useId, useRef, useState } from "react";
import { GoblinMark, GoblinPortrait } from "./GoblinArt";
import { Icon } from "./Icon";
import { providerLabel, ROLE_LABEL, sessionActivity, type CrewRole } from "./session-identity";
import type { Chat } from "./workspace-api";

export const APPEARANCE_KEY = "goblins.preferences.appearance.v1";
export type Appearance = "arcade" | "minimal";
export function readAppearance(): Appearance {
  try { return localStorage.getItem(APPEARANCE_KEY) === "minimal" ? "minimal" : "arcade"; }
  catch { return "arcade"; }
}

/** Original artwork is the fallback, including the neutral mascot. No
 * identity or result is inferred from provider, generated prose or motion. */
export function PixelGoblin({ role = "neutral", activity }: { role?: CrewRole; activity?: string }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    const node = ref.current;
    if (!node || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(entries => {
      setVisible(entries.some(entry => entry.isIntersecting) && !document.hidden);
    });
    const onVisibility = () => {
      if (document.hidden) setVisible(false);
      else { observer.unobserve(node); observer.observe(node); }
    };
    observer.observe(node);
    document.addEventListener("visibilitychange", onVisibility);
    return () => { observer.disconnect(); document.removeEventListener("visibilitychange", onVisibility); };
  }, []);
  const motion = visible && (activity === "Working" || activity === "Terminal active") ? "working" :
    visible && (activity === "Queued" || activity === "Messages queued") ? "waiting" :
    visible && activity === "Needs inspection" ? "attention" : undefined;
  return <span ref={ref} className={"pixel-goblin role-" + role} aria-hidden="true">
    {role === "neutral" ? <GoblinMark /> : <GoblinPortrait role={role} motion={motion} />}
  </span>;
}

export function CrewSessionRow({ chat, role, fresh, project, onOpen, disabled }: {
  chat: Chat; role: CrewRole; fresh: boolean; project: string; onOpen: () => void; disabled?: boolean;
}) {
  const activity = sessionActivity(chat, fresh);
  const detailId = useId();
  return <button type="button" className="crew-session-row" data-role={role} data-activity={activity}
    disabled={disabled} onClick={onOpen}
    aria-label={`Open ${chat.title || chat.id} conversation`} aria-describedby={detailId}
    title={disabled ? "Exact project scope unavailable" : undefined}>
    <span className="crew-portrait-frame"><PixelGoblin role={role} activity={activity} /></span>
    <span className="crew-session-copy">
      <span className="crew-role-ribbon">{ROLE_LABEL[role]}</span>
      <strong>{chat.title || "Untitled conversation"}</strong>
      <span className="crew-session-details" id={detailId}>
        <small>{providerLabel(chat.kind)} · {project}</small>
        <span className="crew-activity" data-activity={activity}>{activity}</span>
      </span>
    </span>
    <Icon name="chevron" />
  </button>;
}

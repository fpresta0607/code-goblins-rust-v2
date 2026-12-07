import { useEffect, useRef, useState } from "react";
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
  const motion = visible && activity === "Working" ? "working" :
    visible && activity === "Queued" ? "waiting" : undefined;
  return <span ref={ref} className={"pixel-goblin role-" + role} aria-hidden="true">
    {role === "neutral" ? <GoblinMark /> : <GoblinPortrait role={role} motion={motion} />}
  </span>;
}

export function CrewSessionRow({ chat, role, fresh, project, onOpen, disabled }: {
  chat: Chat; role: CrewRole; fresh: boolean; project: string; onOpen: () => void; disabled?: boolean;
}) {
  const activity = sessionActivity(chat, fresh);
  return <button type="button" className="crew-session-row" disabled={disabled} onClick={onOpen}
    aria-label={`Open ${chat.title || chat.id} conversation`} title={disabled ? "Exact project scope unavailable" : undefined}>
    <PixelGoblin role={role} activity={activity} />
    <span className="crew-session-copy">
      <strong>{chat.title || "Untitled conversation"}</strong>
      <small>{ROLE_LABEL[role]} · {providerLabel(chat.kind)} · {project}</small>
    </span>
    <span className="crew-activity" data-activity={activity}>{activity}</span>
    <Icon name="chevron" />
  </button>;
}

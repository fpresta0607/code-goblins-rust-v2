import type { ButtonHTMLAttributes, ReactNode } from "react";
import { PixelCharacter, type CharacterRole } from "./pixel-character";

/** Decorative identity plus one concise heading. Do not assign a role from prose. */
export function QuestWelcome({ character, title, context, className = "" }: {
  character: CharacterRole; title: string; context?: ReactNode; className?: string;
}) {
  return <div className={"workshop-welcome "+className}>
    <PixelCharacter character={character} />
    {context}
    <h2 className="workshop-gradient-heading">{title}</h2>
  </div>;
}
export type WorkshopTone = "jade" | "sky" | "lavender" | "gold";
export function LauncherChoice({ glyph, children, tone = "jade", className = "", ...props }:
  ButtonHTMLAttributes<HTMLButtonElement> & {glyph: ReactNode; tone?: WorkshopTone}) {
  return <button {...props} type={props.type || "button"} className={"workshop-launcher-choice "+className} data-tone={tone}>
    <span className="launcher-glyph" aria-hidden="true">{glyph}</span><strong>{children}</strong>
  </button>;
}
/** Activity remains text, not color or animation alone. */
export function ActivityPips({ live, children }: { live: boolean; children: ReactNode }) {
  return <span className="workshop-activity" data-live={live}>
    <span className="workshop-pips" aria-hidden="true"><i/><i/><i/></span>{children}
  </span>;
}

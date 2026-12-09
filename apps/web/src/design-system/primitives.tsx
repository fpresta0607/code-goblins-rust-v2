import type { ButtonHTMLAttributes, ReactNode } from "react";
import { PixelCharacter, type CharacterRole } from "./pixel-character";

/** Decorative identity plus one concise heading. Do not assign a role from prose. */
export function QuestWelcome({ character, title, context, portrait, className = "" }: {
  character: CharacterRole; title: string; context?: ReactNode; portrait?: ReactNode; className?: string;
}) {
  return <div className={"workshop-welcome "+className}>
    {portrait ?? <PixelCharacter character={character} />}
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

/** Short supporting metadata with text separators rather than badge chrome. */
export function MetadataLine({items}: {items: readonly ReactNode[]}) {
  const visible=items.filter(item=>item!==null&&item!==undefined&&item!==false&&item!=="");
  return <span className="workshop-metadata">{visible.map((item,i)=><span className="metadata-item" key={i}>{i>0&&<span className="metadata-dot" aria-hidden="true">·</span>}{item}</span>)}</span>;
}
export function QuietStatus({tone="neutral",children}: {tone?:"neutral"|"live"|"attention"|"error";children:ReactNode}) {
  return <span className="workshop-status" data-tone={tone}>{children}</span>;
}

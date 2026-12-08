// Original Code Goblins artwork; see NOTICE.md and LICENSE.code-goblins.
// Appearance preferences are presentation only, not runtime identity or authority.
import { createContext, useContext, useState, type ReactNode } from "react";
import { PixelCharacter, type CharacterMotion } from "./design-system/pixel-character";

const mark = new URL("./assets/goblin-mark.svg", import.meta.url).href;
const app = new URL("./assets/goblin-app.png", import.meta.url).href;

export type ArtPack = "classic" | "workshop";
export const ART_PACK_KEY = "goblins.preferences.art-pack.v1";
export function readArtPack(): ArtPack {
  try { return localStorage.getItem(ART_PACK_KEY) === "workshop" ? "workshop" : "classic"; }
  catch { return "classic"; }
}
const ArtPackContext = createContext<{pack: ArtPack; selectPack: (pack: ArtPack) => void}>({pack:"classic",selectPack:()=>{}});
export function ArtPackProvider({children}: {children: ReactNode}) {
  const [pack,setPack]=useState<ArtPack>(readArtPack);
  const selectPack=(next:ArtPack)=>{
    setPack(next);
    try { localStorage.setItem(ART_PACK_KEY,next); } catch { /* session preference remains usable */ }
  };
  return <ArtPackContext.Provider value={{pack,selectPack}}>{children}</ArtPackContext.Provider>;
}
export function useArtPack(){return useContext(ArtPackContext);}

export function GoblinMark() {
  return <img className="goblin-mark" src={mark} alt="" aria-hidden="true" />;
}

export type GoblinRole = "ceo" | "builder" | "reviewer" | "tester" | "planner" | "finisher";
export type GoblinMotion = "working" | "waiting" | "attention" | "celebrate";

export function GoblinWelcome({role="neutral"}:{role?:GoblinRole|"neutral"}) {
  const {pack}=useArtPack();
  if(role!=="neutral")return <span className="goblin-welcome" data-art-pack={pack}><GoblinPortrait role={role}/></span>;
  return pack==="classic"
    ? <img className="goblin-welcome" data-art-pack="classic" src={app} alt="" aria-hidden="true" />
    : <span className="goblin-welcome" data-art-pack="workshop"><PixelCharacter/></span>;
}

// The classic atlas is the default. Alternate pixel art remains editable and
// intentionally shares the same explicit role and activity bindings.
export function GoblinPortrait({ role = "builder", motion, pack:override }: {
  role?: GoblinRole; motion?: GoblinMotion; pack?: ArtPack;
}) {
  const {pack:preferred}=useArtPack();
  const pack=override||preferred;
  return pack==="classic"
    ? <span className={`goblin-portrait goblin-${role}${motion ? ` goblin-motion-${motion}` : ""}`} data-art-pack="classic" aria-hidden="true" />
    : <span className={`goblin-portrait goblin-${role}`} data-art-pack="workshop" aria-hidden="true"><PixelCharacter character={role} motion={motion && motion!=="celebrate" ? motion as CharacterMotion : "still"}/></span>;
}

import { useState } from "react";
import { createRoot } from "react-dom/client";
import type { CharacterRole } from "./pixel-character";
import { ArtPackProvider, GoblinWelcome, GoblinPortrait, useArtPack } from "../GoblinArt";
import { ActivityPips, LauncherChoice, QuestWelcome } from "./primitives";
import { Icon } from "../Icon";
import "./workshop.css";
import "./preview.css";

const roles: CharacterRole[]=["neutral","ceo","builder","reviewer","tester","planner","finisher"];
type Mode="chat"|"split"|"launcher"|"art";
function Preview(){
  const [mode,setMode]=useState<Mode>("chat");
  const {pack,selectPack}=useArtPack();
  const [draft,setDraft]=useState("");
  const [motion,setMotion]=useState(false);
  const chat=<section className="preview-chat" aria-label="CEO example">
    <header><GoblinWelcome role="ceo"/><strong>CEO</strong><span className="preview-spacer"/><small>Fixture</small></header>
    {mode==="chat"?<div className="preview-welcome"><QuestWelcome character="ceo" portrait={<GoblinWelcome role="ceo"/>} title="Start your quest" context={<small>Your workshop</small>}/></div>:<div className="preview-transcript"><p className="preview-user">Review the latest changes.</p><div className="preview-agent"><GoblinWelcome role="ceo"/><strong>CEO</strong></div><p>I'll have the Builder inspect the changes and the Tester check them independently.</p><button className="preview-session" onClick={()=>setMode("split")}><GoblinPortrait role="builder" motion={motion?"working":undefined}/><span><strong>Builder</strong><small>Inspecting changes</small></span><Icon name="chevron"/></button><ActivityPips live={motion}>Sample activity</ActivityPips></div>}
    <div className="preview-composer"><textarea aria-label="Sample draft" placeholder="Give your Goblins a mission…" value={draft} onChange={event=>setDraft(event.target.value)}/><div><button onClick={()=>setMode("launcher")} aria-label="Open tools"><Icon name="plus"/></button><small>Auto · Plan</small><span className="preview-spacer"/><button disabled aria-label="Preview only, cannot send">↑</button></div></div>
  </section>;
  return <main><nav className="preview-nav"><strong className="workshop-gradient-heading">Code Goblins</strong><span className="preview-spacer"/>{(["chat","split","launcher","art"] as const).map(item=><button key={item} aria-pressed={item===mode} onClick={()=>setMode(item)}>{({chat:"Home",split:"Inspect",launcher:"New tile",art:"Art"})[item]}</button>)}</nav>
  {mode==="art"?<section className="preview-art"><h2 className="workshop-gradient-heading">Meet the crew</h2><label>Characters <select value={pack} onChange={event=>selectPack(event.target.value==="workshop"?"workshop":"classic")}><option value="classic">Original Goblins</option><option value="workshop">Pixel Workshop</option></select></label> <label><input type="checkbox" checked={motion} onChange={event=>setMotion(event.target.checked)}/> Demo motion</label><div>{roles.map(role=><figure key={role}>{role==="neutral"?<GoblinWelcome/>:<GoblinPortrait role={role} motion={motion?"working":undefined}/>}<figcaption>{role}</figcaption></figure>)}</div></section>:<div className={"preview-layout "+(mode==="chat"?"":"is-split")}>{chat}{mode==="split"?<section className="preview-chat" aria-label="Builder example"><header><GoblinWelcome role="builder"/><strong>Builder</strong><span className="preview-spacer"/><small>Fixture</small></header><div className="preview-transcript"><p>I’m inspecting the scheduler.</p><details><summary>Tool activity</summary><pre>cargo test --locked</pre></details><ActivityPips live={motion}>Sample stream</ActivityPips><button onClick={()=>setMotion(value=>!value)}>Toggle sample animation</button></div></section>:mode==="launcher"?<section className="preview-chat preview-launcher"><header><strong>New tile</strong><span className="preview-spacer"/><button onClick={()=>setMode("chat")} aria-label="Close sample tile">×</button></header><div><h2 className="workshop-gradient-heading">Explore</h2><input placeholder="Find a tool or conversation…" aria-label="Sample search"/><div className="preview-tools"><LauncherChoice glyph={<Icon name="comment"/>} onClick={()=>setMode("split")}>Chat</LauncherChoice><LauncherChoice glyph={<Icon name="terminal"/>} tone="sky" onClick={()=>setMode("split")}>Terminal</LauncherChoice><LauncherChoice glyph={<Icon name="stacked"/>} tone="lavender" onClick={()=>setMode("art")}>Crew</LauncherChoice></div></div></section>:null}</div>}
  <footer>Design fixture · No controller, live session, or action is connected.</footer></main>;
}
const root=document.getElementById("root");if(!root)throw Error("Missing preview root");createRoot(root).render(<ArtPackProvider><Preview/></ArtPackProvider>);

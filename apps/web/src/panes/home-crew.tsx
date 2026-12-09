import { PixelGoblin } from "../ArcadeUI";
import { ProviderIdentity } from "../design-system/provider-mark";
import { homeCrew, providerLabel, ROLE_LABEL } from "../session-identity";
import { useWorkspace } from "../workspace-state";
import { Icon } from "../Icon";

/** The V1 live crew row is a lightweight read-only projection of V2 state.
 * Choosing a portrait opens an existing conversation, never starts a turn. */
export function HomeCrewStrip({projectId}:{projectId:string}){
  const {chats,projects,ceoBinding,taskRecords,crewFresh,connected,open,openProject}=useWorkspace();
  if(!ceoBinding)return null;
  const fresh=connected&&crewFresh;
  const crew=homeCrew(chats,projects,ceoBinding,taskRecords,fresh);
  if(!crew.length)return null;
  return <section className="home-crew-strip" aria-label="Goblins at work">
    <ul className="home-crew-members">
      {crew.slice(0,8).map(({chat,scope,title,role,activity})=><li key={chat.id}>
        <button type="button" className="home-crew-member" data-activity={activity}
          title={scope ? title+" · "+scope.name+" · "+activity : title+" · Scope unavailable"}
          aria-label={"Inspect "+title+" · "+(scope?.name||"Scope unavailable")+" · "+activity}
          disabled={!scope||!connected||!fresh}
          onClick={()=>{if(!scope)return;if(scope.id===projectId)open("chat",chat.id,"right");else openProject(scope.id,"chat",chat.id);}}>
          <span className="home-crew-portrait"><PixelGoblin role={role} activity={activity}/><span className="home-crew-dot" aria-hidden="true"/></span>
          <span className="home-crew-copy">
            <strong>{role==="neutral"?title:ROLE_LABEL[role]}</strong>
            {role!=="neutral"&&<span className="home-crew-goal">{title}</span>}
            <small><ProviderIdentity name={chat.kind} label={providerLabel(chat.kind)}/>{scope?.name||"Scope unavailable"}</small>
            {(activity==="Needs inspection"||!fresh)&&<small className="home-crew-attention">{fresh?"Needs your attention":"Last reported"}</small>}
          </span>
        </button>
      </li>)}
    </ul>
    <button type="button" className="icon-button home-crew-more" title="Inspect crew" aria-label={crew.length>8?"Inspect all "+crew.length+" Goblins":"Inspect crew"} onClick={()=>open("crew")}>{crew.length>8?<span>+{crew.length-8}</span>:<Icon name="stacked"/>}</button>
  </section>;
}

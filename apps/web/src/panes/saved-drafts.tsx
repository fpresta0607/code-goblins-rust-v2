import {useRef,useState} from "react";
import {useWorkspace,useRemote,message} from "../workspace-state";
import type {SavedDraft} from "../workspace-api";

type Pending = {id:string;text:string;revision?:number};
export function SavedDrafts({projectId,slotId,text,onRestore,disabled}:{
  projectId:string;slotId:string;text:string;onRestore:(text:string)=>void;disabled:boolean;
}) {
  const {api,connected,notify}=useWorkspace();
  const list=useRemote("drafts:"+projectId,signal=>api.draftSummaries(projectId,signal));
  const [selected,setSelected]=useState<SavedDraft|null>(null);
  const [pending,setPending]=useState<Pending|null>(null);
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState("");
  const lock=useRef(false);
  const latestText=useRef(text);
  latestText.current=text;
  const begin=()=>{if(lock.current||!connected||disabled)return false;lock.current=true;setBusy(true);setError("");return true};
  const end=()=>{lock.current=false;setBusy(false)};
  const load=async(id:string)=>{
    if(!begin())return;
    try {setSelected(await api.readDraft(projectId,id))}
    catch(e){setError(message(e))}
    finally{end()}
  };
  const save=async(clear=false)=>{
    if(!begin())return;
    const request=pending??{id:selected?.id??slotId,text:clear?"":latestText.current,revision:selected?.revision};
    setPending(request);
    try{
      const saved=await api.saveDraft(projectId,request.id,request.text,request.revision);
      setSelected(saved);setPending(null);list.refresh();notify("Draft snapshot saved. Nothing was sent.");
    }catch(e){setError(message(e))}
    finally{end()}
  };
  const locked=busy||disabled||!connected;
  return <section aria-label="Saved drafts" className="saved-drafts">
    <p className="muted small">Owner-only project snapshots are stored in the controller. Open a saved slot on another authorized Home client to restore it. Saving never sends a message; a snapshot remains until you clear or replace it.</p>
    <div className="saved-draft-controls">
      <select aria-label="Saved draft slot" value={selected?.id||""} disabled={locked||!!pending} onChange={e=>{if(e.target.value)void load(e.target.value);else setSelected(null)}}>
        <option value="">This tile's new slot</option>
        {list.value?.map(d=><option key={d.id} value={d.id}>{new Date(d.updated_at_ms).toLocaleString()} · {d.bytes?d.bytes+" bytes":"Empty slot"} · {d.id.slice(-8)}</option>)}
      </select>
      <button type="button" disabled={locked||!!pending} onClick={list.refresh}>Refresh slots</button>
    </div>
    {(list.error||error)&&<p role="alert">{error||list.error}</p>}
    {selected&&<>
      <pre className="saved-draft-preview">{selected.text||"(Empty slot)"}</pre>
      <p className="muted small">Revision {selected.revision}</p>
      <button type="button" disabled={locked||!!pending||!selected.text} onClick={()=>{
        if(latestText.current&&latestText.current!==selected.text&&!window.confirm("Replace the current unsent composer text with this saved draft?"))return;
        onRestore(selected.text);
      }}>Restore to composer</button>
    </>}
    <div className="saved-draft-controls">
      <button type="button" disabled={locked||(!pending&&!text.trim())} onClick={()=>void save()}>{busy?"Working…":pending?"Retry exact save":selected?"Update saved draft":"Save draft"}</button>
      {selected&&<button type="button" disabled={locked||!!pending||!selected.text} onClick={()=>{if(window.confirm("Clear the saved snapshot? The composer is unchanged."))void save(true)}}>Clear saved draft</button>}
    </div>
    {pending&&!busy&&<><p className="muted small">The save response may have been lost. Retry preserves the original slot, revision and text. Inspect the latest saved slot before any new update.</p><button type="button" disabled={locked} onClick={()=>{setPending(null);setSelected(null);list.refresh()}}>Stop retrying and inspect slots</button></>}
  </section>;
}

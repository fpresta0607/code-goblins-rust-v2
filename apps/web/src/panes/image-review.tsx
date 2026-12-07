import { useEffect, useRef, useState, type PointerEvent } from "react";
import { useWorkspace, uniqueId, message } from "../workspace-state";
type Mark = {x:number;y:number;note:string};
export function ImageReview({projectId,path}:{projectId:string;path:string}) {
  const {api,connected,notify}=useWorkspace();
  const [image,setImage]=useState<{url:string;sha256:string;width:number;height:number}|null>(null);
  const [marks,setMarks]=useState<Mark[]>([]);
  const [error,setError]=useState("");
  const [note,setNote]=useState("");
  const [revision,setRevision]=useState(0);
  const [busy,setBusy]=useState(false);
  const [savedId,setSavedId]=useState<string|null>(null);
  const [decoded,setDecoded]=useState(false);
  const [pending,setPending]=useState<{id:string;sha256:string;title:string;body:string}|null>(null);
  const previousHash=useRef<string|null>(null);
  const inFlight=useRef(false);
  useEffect(()=>{
    const controller=new AbortController();
    let url:string|undefined;
    setImage(null);setDecoded(false);setError("");
    if(connected) void api.image(projectId,path,controller.signal).then(value=>{
      if(controller.signal.aborted)return;
      if(previousHash.current!==null && previousHash.current!==value.sha256) {
        setMarks([]);setNote("");setSavedId(null);setPending(null);
        setError("Image bytes changed. Previous review marks were cleared; saved context remains unchanged.");
      }
      previousHash.current=value.sha256;
      url=URL.createObjectURL(value.blob);
      setImage({url,sha256:value.sha256,width:value.width,height:value.height});
    }).catch(e=>{if(!controller.signal.aborted)setError(message(e))});
    return()=>{controller.abort();if(url)URL.revokeObjectURL(url)};
  },[api,projectId,path,revision,connected]);
  const add=(event:PointerEvent<HTMLImageElement>)=>{
    if(!image||!decoded||busy||savedId||pending||!note.trim()||marks.length>=32)return;
    const r=event.currentTarget.getBoundingClientRect();
    if(!r.width||!r.height)return;
    const x=Math.min(100,Math.max(0,100*(event.clientX-r.left)/r.width));
    const y=Math.min(100,Math.max(0,100*(event.clientY-r.top)/r.height));
    setMarks(old=>[...old,{x:Number(x.toFixed(2)),y:Number(y.toFixed(2)),note:note.trim()}]);
    setNote("");
  };
  const save=async()=>{
    if(!image||!decoded||!connected||!marks.length||busy||savedId||inFlight.current)return;
    inFlight.current=true;setBusy(true);setError("");
    try{
      // A lost response is not proof that nothing was written. Retries use
      // exactly the original id and body (the context API is idempotent).
      const request=pending??{
        id:uniqueId("image-review"),
        sha256:image.sha256,
        title:"Visual review: "+Array.from(path).slice(0,58).join(""),
        body:JSON.stringify({version:1,kind:"image-review",path,sha256:image.sha256,width:image.width,height:image.height,marks},null,2),
      };
      const latest=await api.image(projectId,path);
      if(latest.sha256!==request.sha256)throw Error("Image changed. Reload before saving review.");
      setPending(request);
      await api.saveContext(projectId,{id:request.id,title:request.title,body:request.body});
      setSavedId(request.id);
      setPending(null);
      notify("Visual review saved in project context.");
    }catch(e){setError(message(e))}finally{inFlight.current=false;setBusy(false)}
  };
  return <section className="image-review" aria-label="Image review">
    <div className="file-title"><span title={path}>{path}</span><button type="button" disabled={busy} onClick={()=>setRevision(v=>v+1)}>Reload image</button></div>
    {!connected?<p className="muted">Reconnect to load a project image.</p>:error&&<p role="alert">{error}</p>}
    {connected&&!image&&!error&&<p role="status">Loading image…</p>}
    {connected&&image&&<>
      <p className="muted small">{image.width} × {image.height} · SHA-256 {image.sha256.slice(0,12)}</p>
      <div className="image-review-stage">
        <img src={image.url} alt={path} onPointerUp={add} onLoad={()=>setDecoded(true)} onError={()=>{setDecoded(false);setError("The browser could not decode this image.")}} draggable={false}/>
        {marks.map((m,i)=><span key={i} className="image-review-mark" style={{left:m.x+"%",top:m.y+"%"}} aria-hidden="true">{i+1}</span>)}
      </div>
      <label>Review note (then select a point in the image)<textarea aria-label="Review note" value={note} maxLength={512} disabled={!decoded||busy||!!savedId||!!pending||marks.length>=32} onChange={e=>setNote(e.target.value)}/></label>
      <button type="button" disabled={!decoded||!note.trim()||busy||!!savedId||!!pending||marks.length>=32} onClick={()=>{setMarks(old=>[...old,{x:50,y:50,note:note.trim()}]);setNote("")}}>Add centered note</button>
      <ol>{marks.map((m,i)=><li key={i}>{m.note} <small>({m.x}%, {m.y}%)</small><button type="button" aria-label={"Remove note "+(i+1)} disabled={busy||!!savedId||!!pending} onClick={()=>setMarks(old=>old.filter((_,j)=>i!==j))}>Remove</button></li>)}</ol>
      <button type="button" disabled={!decoded||!marks.length||busy||!!savedId} onClick={()=>void save()}>{busy?"Saving…":pending?"Retry saving review":"Save review to project context"}</button>
      {pending&&!busy&&<p className="muted">The previous save may have succeeded. Retry uses the same review identity.</p>}
      {savedId&&<p role="status">Saved as {savedId}. Ask the selected harness to read this project context entry and apply the review. No changes or agent turns were started.</p>}
      <small className="muted">Notes identify these exact image bytes. This is a point-review tool, not a pixel editor or automatic agent command.</small>
    </>}
  </section>
}

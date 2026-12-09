import { useEffect, useRef, useState, type RefObject } from "react";
import { Icon } from "./Icon";
import { recordingWav } from "./speech-audio";
import { type SpeechHistory, type WorkspaceClient } from "./workspace-api";

type Recording = {
  cancelled: boolean; stream?: MediaStream; recorder?: MediaRecorder;
  timeout?: ReturnType<typeof setTimeout>; chunks: Blob[]; bytes: number;
  controller: AbortController; finish: boolean;
};
const errorMessage = (error:unknown) => error instanceof Error ? error.message : String(error);

export function SpeechControls({api,project,disabled,input,onInsert}:{
  api:WorkspaceClient; project:string; disabled:boolean; input:RefObject<HTMLTextAreaElement|null>;
  onInsert:(text:string)=>void;
}) {
  const [phase,setPhase]=useState<"idle"|"starting"|"recording"|"transcribing">("idle");
  const [error,setError]=useState("");
  const [history,setHistory]=useState<SpeechHistory|null>(null);
  const [historyOpen,setHistoryOpen]=useState(false);
  const [loading,setLoading]=useState(false);
  const [notice,setNotice]=useState("");
  const active=useRef<Recording|null>(null);
  const dialog=useRef<HTMLDialogElement>(null);
  const historyButton=useRef<HTMLButtonElement>(null);
  const insert=useRef(onInsert);
  insert.current=onInsert;
  const disabledRef=useRef(disabled);
  disabledRef.current=disabled;
  const alive=useRef(true);
  const historyRequest=useRef<AbortController|null>(null);
  const closeRecording=(session:Recording)=>{
    clearTimeout(session.timeout);
    session.stream?.getTracks().forEach(track=>track.stop());
  };
  const abandon=()=>{
    const session=active.current;
    if (!session) return;
    active.current=null;
    session.cancelled=true;
    session.controller.abort();
    if(session.recorder && session.recorder.state!=="inactive")session.recorder.stop();
    closeRecording(session);
  };
  useEffect(()=>{
    alive.current=true;
    return ()=>{alive.current=false;historyRequest.current?.abort();abandon();};
  },[api,project]);
  const refresh=async()=>{
    historyRequest.current?.abort();
    const request=new AbortController();
    historyRequest.current=request;
    setLoading(true);setError("");
    const current=()=>alive.current && historyRequest.current===request && !request.signal.aborted;
    try{const value=await api.speechHistory(project,request.signal);if(current())setHistory(value);}
    catch(error){if(current())setError(errorMessage(error));}
    finally{if(current())setLoading(false);}
  };
  const openHistory=()=>{setHistoryOpen(true);void refresh();};
  useEffect(()=>{
    if(historyOpen && dialog.current && !dialog.current.open)dialog.current.showModal();
  },[historyOpen]);
  const stop=()=>{
    const session=active.current;
    if(!session || session.finish)return;
    session.finish=true;
    if(!session.recorder){abandon();setPhase("idle");return;}
    if(session.recorder.state!=="inactive")session.recorder.stop();
    closeRecording(session);
  };
  const start=async()=>{
    if(active.current || disabledRef.current)return;
    const session:Recording={cancelled:false,chunks:[],bytes:0,controller:new AbortController(),finish:false};
    active.current=session;setPhase("starting");setError("");setNotice("");
    const current=()=>alive.current && active.current===session && !session.cancelled;
    try{
      const available=await api.speechHistory(project,session.controller.signal);
      if(!current())return;
      setHistory(available);
      if(!available.status.configuration_ready)throw new Error(available.status.message);
      if(!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder==="undefined")throw new Error("Microphone capture is unavailable in this client.");
      const stream=await navigator.mediaDevices.getUserMedia({audio:{channelCount:1},video:false});
      if(!current()){stream.getTracks().forEach(track=>track.stop());return;}
      session.stream=stream;
      const recorder=new MediaRecorder(stream);
      session.recorder=recorder;
      recorder.ondataavailable=event=>{
        if(!current())return;
        session.bytes+=event.data.size;
        if(session.bytes>8*1024*1024){abandon();setPhase("idle");setError("Audio exceeded the recording limit.");return;}
        if(event.data.size)session.chunks.push(event.data);
      };
      recorder.onerror=()=>{if(current()){abandon();setPhase("idle");setError("Microphone recording failed.");}};
      recorder.onstop=async()=>{
        closeRecording(session);
        if(!current())return;
        setPhase("transcribing");
        try{
          const wav=await recordingWav(session.chunks);
          if(!current())return;
          const entry=await api.recognizeSpeech(project,wav,session.controller.signal);
          if(!current())return;
          setHistory(old=>old?{...old,entries:[entry,...old.entries.filter(item=>item.id!==entry.id)].slice(0,100)}:old);
          if(!disabledRef.current)insert.current(entry.text);
          else setNotice("Saved to Speech history.");
        }catch(error){if(current())setError(errorMessage(error));}
        finally{if(current()){active.current=null;setPhase("idle");}session.chunks=[];}
      };
      recorder.start(250);
      session.timeout=setTimeout(stop,55_000);
      setPhase("recording");
    }catch(error){
      if(current()){abandon();setPhase("idle");setError(errorMessage(error));}
    }
  };
  const controls=useRef({start,stop});
  controls.current={start,stop};
  useEffect(()=>{
    let held=false;
    const down=(event:KeyboardEvent)=>{
      if(document.activeElement!==input.current || event.code!=="Space" || !event.ctrlKey || !event.shiftKey || event.altKey || event.metaKey)return;
      event.preventDefault();
      if(!event.repeat && !active.current && !disabledRef.current){held=true;void controls.current.start();}
    };
    const up=(event:KeyboardEvent)=>{
      if(held && (event.code==="Space" || event.key==="Control" || event.key==="Shift")){
        held=false;controls.current.stop();
      }
    };
    const blur=()=>{if(held){held=false;controls.current.stop();}};
    window.addEventListener("keydown",down);window.addEventListener("keyup",up);window.addEventListener("blur",blur);
    return()=>{window.removeEventListener("keydown",down);window.removeEventListener("keyup",up);window.removeEventListener("blur",blur);};
  },[input]);
  const close=()=>{dialog.current?.close();setHistoryOpen(false);historyButton.current?.focus();};
  return <div className="speech-controls">
    <button type="button" className={"icon-button speech-mic "+(phase==="recording"?"is-recording":"")}
      aria-label={phase==="recording"?"Stop dictation":phase==="starting"?"Cancel dictation":"Dictate"}
      aria-pressed={phase==="recording"} disabled={phase==="transcribing" || (disabled && phase==="idle")}
      title="Dictate · hold Ctrl+Shift+Space in the message box"
      onClick={()=>{if(active.current)stop();else void start();}}>
      <Icon name={phase==="recording"?"stop-circle":"mic"} />
    </button>
    <button type="button" ref={historyButton} className="icon-button" aria-label="Speech history" title="Speech history" onClick={openHistory}><Icon name="clock" /></button>
    {phase!=="idle" && <small role="status">{phase==="starting"?"Preparing…":phase==="recording"?"Listening…":"Transcribing…"}</small>}
    {!historyOpen && (error || notice) && <span role="status" className="speech-note">{error || notice}</span>}
    {historyOpen && <dialog ref={dialog} className="speech-history" aria-label="Speech history" onCancel={event=>{event.preventDefault();close();}} onClick={event=>{if(event.target===event.currentTarget)close();}}>
      <header><div><small>LOCAL VOICE</small><h2>Speech history</h2></div><button type="button" className="icon-button" aria-label="Close speech history" onClick={close}><Icon name="close" /></button></header>
      <p className="muted small">{history?.status.message || (loading?"Loading…":"Local speech history unavailable.")}</p>
      <p className="muted small">Dictations stay on this controller. Insert into your draft, copy or delete. Nothing sends automatically.</p>
      {error && <p role="alert">{error}</p>}
      <div className="speech-history-list">
        {!loading && !history?.entries.length && <p className="muted">No saved dictations.</p>}
        {history?.entries.map(entry=><article key={entry.id}>
          <small>{new Date(entry.created_at_ms).toLocaleString()}</small><p>{entry.text}</p>
          <div className="inline-actions">
            <button type="button" disabled={disabled} onClick={()=>{insert.current(entry.text);close();}}>Insert</button>
            <button type="button" disabled={!navigator.clipboard} onClick={()=>{void navigator.clipboard.writeText(entry.text).then(()=>setNotice("Copied."),err=>setError(errorMessage(err)));}}>Copy</button>
            <button type="button" disabled={loading} onClick={()=>{void api.deleteSpeech(project,entry.id).then(()=>refresh(),err=>setError(errorMessage(err)));}}>Delete</button>
          </div>
        </article>)}
      </div>
      {notice && <small role="status">{notice}</small>}
      <button type="button" disabled={loading} onClick={()=>void refresh()}>Refresh history</button>
    </dialog>}
  </div>;
}

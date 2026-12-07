"use strict";
const el = id => document.getElementById(id);
const connection = el("connection"), notice = el("notice"), dashboard = el("dashboard"), pairing = el("pair");
let busy = false, refreshing = false, previous = "";
function node(tag, text, parent) { const item = document.createElement(tag); if (text != null) item.textContent = text; if (parent) parent.append(item); return item; }
function clearDashboard() { previous = ""; dashboard.hidden = true; el("questions").replaceChildren(); el("projects").replaceChildren(); el("device").textContent = ""; }
async function request(path, input) {
  const res = await fetch(path, { credentials:"same-origin", cache:"no-store", ...(input === undefined ? {} : {method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify(input)}) });
  const data = await res.json(); if (!res.ok) { const error = new Error(data.error || "Request failed"); error.status = res.status; throw error; } return data;
}
function render(data) {
  pairing.hidden = true; dashboard.hidden = false; connection.textContent = "Connected to your controller"; el("device").textContent = data.device.label;
  const questions = el("questions"), projects = el("projects"); questions.replaceChildren(); projects.replaceChildren();
  const pending = data.questions.filter(q => !q.answer);
  if (!pending.length) node("p","No pending owner questions in your granted projects.",questions);
  for (const q of pending) {
    const card = node("article",null,questions); node("h3",data.projects.find(p => p.id === q.project_id)?.name || q.project_id,card); node("p",q.prompt,card);
    const form = node("form",null,card);
    const action = async answer => {
      if (busy || !confirm("Record this decision? An existing different decision cannot be replaced.")) return;
      busy = true; notice.textContent = ""; for (const button of form.querySelectorAll("button")) button.disabled = true;
      try { await request(`/api/projects/${encodeURIComponent(q.project_id)}/questions/${encodeURIComponent(q.id)}/answer`,answer); notice.textContent = "Decision recorded."; }
      catch (err) { notice.textContent = err.message; }
      finally { busy = false; previous = ""; document.activeElement?.blur(); await refresh(); }
    };
    q.choices.forEach((choice,index) => { const button=node("button",`${choice}${q.recommended===index ? " (recommended)" : ""}`,form); button.type="button"; if(q.recommended===index) button.className="recommended"; button.onclick=()=>action({kind:"choice",index}); });
    const label=node("label","Custom answer",form), input=node("textarea",null,label); input.rows=2; input.maxLength=8192;
    const send=node("button","Send custom answer",form); send.type="submit"; form.onsubmit=e=>{e.preventDefault(); if(input.value.trim()) void action({kind:"custom",text:input.value});};
    const skip=node("button","Skip",form); skip.type="button"; skip.onclick=()=>action({kind:"skip"});
  }
  for (const project of data.projects) {
    const card=node("article",null,projects); node("h3",project.name,card);
    const tasks=data.tasks.filter(t=>t.project_id===project.id); if(!tasks.length) node("p","No development tasks recorded.",card);
    for (const task of tasks) node("p",`${task.title}\n${task.state.replaceAll("_"," ")}`,card);
  }
}
async function refresh() {
  if (refreshing || busy) return;
  if (!navigator.onLine) { clearDashboard(); connection.textContent = "Offline"; return; }
  refreshing=true;
  try {
    const data = await request("/api/status"), serialized = JSON.stringify(data);
    if (!navigator.onLine) { clearDashboard(); connection.textContent = "Offline"; return; }
    const typing = dashboard.contains(document.activeElement) && document.activeElement.tagName === "TEXTAREA";
    if (serialized !== previous && !typing) { render(data); previous = serialized; }
  }
  catch(err) { clearDashboard(); pairing.hidden=err.status!==401; connection.textContent=err.status===401?"Device is not paired":"Controller unavailable"; if(err.status!==401) notice.textContent="Unable to refresh. No cached task or question information is shown."; }
  finally { refreshing=false; }
}
el("pair-form").onsubmit=async e=>{e.preventDefault(); if(busy)return; busy=true; notice.textContent=""; const button=e.target.querySelector("button"); button.disabled=true; try{await request("/api/pair",{code:el("code").value.trim()});el("code").value="";}catch(err){notice.textContent=err.message;}finally{busy=false;button.disabled=false;await refresh();}};
el("refresh").onclick=()=>void refresh();
el("logout").onclick=async()=>{if(busy||!confirm("Revoke access for this device?"))return;busy=true;try{await request("/api/logout",{});clearDashboard();}catch(err){notice.textContent=err.message;}finally{busy=false;await refresh();}};
document.addEventListener("visibilitychange",()=>{if(!document.hidden)void refresh();}); window.addEventListener("offline",()=>{clearDashboard();connection.textContent="Offline";}); window.addEventListener("online",()=>void refresh());
setInterval(()=>{if(!document.hidden)void refresh();},8000); void refresh();
if("serviceWorker" in navigator) navigator.serviceWorker.register("/sw.js").catch(()=>{});

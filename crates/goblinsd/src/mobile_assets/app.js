"use strict";
const el = id => document.getElementById(id);
const connection = el("connection"), notice = el("notice"), dashboard = el("dashboard"), pairing = el("pair");
let busy = false, refreshing = false, previous = "", activeTab = "decisions", ceoAllowed = false, pendingTurn = null;
let ceoBusy = false, ceoRefresh = false, ceoEpoch = 0, deviceId = null;
const transcript = new Map();
const queueDrafts = new Map();
let queueSnapshot = "", queueBusy = false;
let steering = null, lastSteer = null;
function node(tag, text, parent) { const item = document.createElement(tag); if (text != null) item.textContent = text; if (parent) parent.append(item); return item; }
function clearDashboard(revoked = false) {
  previous = ""; dashboard.hidden = true;
  el("questions").replaceChildren(); el("projects").replaceChildren(); el("device").textContent = "";
  ceoAllowed = false; ceoEpoch++; transcript.clear();
  steering = null; el("ceo-steer-status").textContent = "";
  resetQueue(!revoked);
  el("tab-ceo").hidden = true; el("ceo-history").replaceChildren(); el("ceo-status").textContent = "";
  // On transient connection loss retain the exact pending identity in memory.
  // Revocation or a changed device clears all private text and pending state.
  if (revoked) { el("ceo-message").value = ""; pendingTurn = null; lastSteer = null; deviceId = null; }
  updateComposer(); switchTab("decisions");
}
async function request(path, input) {
  const res = await fetch(path, { credentials:"same-origin", cache:"no-store", ...(input === undefined ? {} : {method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify(input)}) });
  const data = await res.json(); if (!res.ok) { const error = new Error(data.error || "Request failed"); error.status = res.status; throw error; } return data;
}
function render(data) {
  if (deviceId !== null && deviceId !== data.device.id) clearDashboard(true);
  deviceId = data.device.id;
  ceoAllowed = data.device.portfolio_ceo === true;
  if (!ceoAllowed) { resetQueue(); steering = null; lastSteer = null; pendingTurn = null; el("ceo-message").value = ""; transcript.clear(); el("ceo-history").replaceChildren(); updateComposer(); }
  el("tab-ceo").hidden = !ceoAllowed;
  if (!ceoAllowed && activeTab === "ceo") switchTab("decisions");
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
    if (activeTab === "ceo" && ceoAllowed) void refreshCeo();
  }
  catch(err) { clearDashboard(err.status===401 || err.status===403); pairing.hidden=err.status!==401; connection.textContent=err.status===401?"Device is not paired":"Controller unavailable"; if(err.status!==401) notice.textContent="Unable to refresh. No cached task or question information is shown."; }
  finally { refreshing=false; }
}
el("pair-form").onsubmit=async e=>{e.preventDefault(); if(busy)return; busy=true; notice.textContent=""; const button=e.target.querySelector("button"); button.disabled=true; try{await request("/api/pair",{code:el("code").value.trim()});el("code").value="";}catch(err){notice.textContent=err.message;}finally{busy=false;button.disabled=false;await refresh();}};
el("refresh").onclick=()=>void refresh();
el("logout").onclick=async()=>{if(busy||!confirm("Revoke access for this device?"))return;busy=true;try{await request("/api/logout",{});clearDashboard(true);}catch(err){notice.textContent=err.message;}finally{busy=false;await refresh();}};
document.addEventListener("visibilitychange",()=>{if(!document.hidden)void refresh();}); window.addEventListener("offline",()=>{clearDashboard();connection.textContent="Offline";}); window.addEventListener("online",()=>void refresh());
function switchTab(tab) {
  if (tab === "ceo" && !ceoAllowed) return;
  activeTab = tab;
  for (const name of ["decisions","ceo","projects"]) {
    el(name+"-panel").hidden = name !== tab;
    el("tab-"+name).setAttribute("aria-pressed", String(name === tab));
  }
  if (tab === "ceo") void refreshCeo();
}
for (const tab of ["decisions","ceo","projects"]) el("tab-"+tab).onclick = () => switchTab(tab);
function updateComposer() {
  el("ceo-message").disabled = ceoBusy || pendingTurn !== null;
  el("ceo-send").disabled = ceoBusy || pendingTurn !== null;
  el("ceo-steer").hidden = !steering?.available;
  el("ceo-steer").disabled = ceoBusy || pendingTurn !== null || !el("ceo-message").value.trim();
  el("ceo-check").hidden = pendingTurn === null;
  el("ceo-check").disabled = ceoBusy;
}
function resetQueue(preserveDrafts = false) {
  queueSnapshot = "";
  if (!preserveDrafts) queueDrafts.clear();
  el("ceo-queue").replaceChildren();
  el("ceo-queue").hidden = true;
}
async function changeQueuedMessage(item, action) {
  if (queueBusy || !ceoAllowed || dashboard.hidden) return;
  const epoch = ceoEpoch;
  queueBusy = true;
  try {
    await request("/api/ceo/queue/"+encodeURIComponent(item.id), action);
    if (epoch !== ceoEpoch) return;
    queueDrafts.delete(item.id);
    el("ceo-status").textContent = {
      edit: "Queued message updated.",
      send_next: "Message will run next at a safe turn boundary.",
      cancel: "Queued message removed."
    }[action.action];
    document.activeElement?.blur();
  } catch (err) {
    if (epoch !== ceoEpoch) return;
    el("ceo-status").textContent = err.message;
    if (err.status === 401 || err.status === 403) { clearDashboard(true); void refresh(); }
  } finally {
    queueBusy = false;
    if (epoch === ceoEpoch && el("ceo-queue").contains(document.activeElement)) document.activeElement.blur();
    queueSnapshot = "";
    void refreshCeo();
  }
}
function renderQueue(queue) {
  const section = el("ceo-queue");
  const serialized = JSON.stringify(queue);
  if (queueBusy || serialized === queueSnapshot || section.contains(document.activeElement)) return;
  queueSnapshot = serialized;
  for (const id of queueDrafts.keys()) if (!queue.some(item => item.id === id)) queueDrafts.delete(id);
  section.replaceChildren();
  section.hidden = queue.length === 0;
  if (!queue.length) return;
  node("h2", "Queued messages", section);
  for (const item of queue) {
    const card = node("article", null, section);
    node("p", item.text, card);
    if (item.blocked_reason) node("p", item.blocked_reason, card);
    const actions = node("div", null, card);
    actions.className = "toolbar";
    const next = node("button", "Send next", actions);
    next.onclick = () => changeQueuedMessage(item, {action:"send_next",expected_revision:item.revision});
    const cancel = node("button", "Remove", actions);
    cancel.onclick = () => {
      if (confirm("Remove this queued message?")) void changeQueuedMessage(item, {action:"cancel",expected_revision:item.revision});
    };
    if (item.editable) {
      const edit = node("details", null, card);
      node("summary", "Edit message", edit);
      const form = node("form", null, edit);
      const input = node("textarea", null, node("label", "Queued message", form));
      input.rows = 3;
      input.maxLength = 8192;
      const draft = queueDrafts.get(item.id);
      input.value = draft?.text ?? item.text;
      edit.open = draft !== undefined;
      input.oninput = () => queueDrafts.set(item.id, {text:input.value,revision:draft?.revision ?? item.revision});
      node("button", "Save changes", form).type = "submit";
      form.onsubmit = event => {
        event.preventDefault();
        const pending = queueDrafts.get(item.id);
        if (!pending || !pending.text.trim()) return;
        if (pending.revision !== item.revision && !confirm("This message changed on another device. Save your draft over its current text?")) return;
        void changeQueuedMessage(item, {action:"edit",text:pending.text,expected_revision:item.revision});
      };
    }
  }
}
async function refreshCeo() {
  if (ceoRefresh || ceoBusy || !ceoAllowed || activeTab !== "ceo" || dashboard.hidden) return;
  ceoRefresh = true;
  const epoch = ceoEpoch;
  try {
    const data = await request("/api/ceo");
    if (epoch !== ceoEpoch || !ceoAllowed || dashboard.hidden) return;
    const turns = Array.isArray(data.turns) ? data.turns : [];
    const queue = Array.isArray(data.queue) ? data.queue : [];
    steering = data.live_steering || null;
    const operations = Array.isArray(steering?.operations) ? steering.operations : [];
    if (pendingTurn?.turnId && operations.some(operation => operation.id === pendingTurn.id)) {
      lastSteer = pendingTurn.id;
      pendingTurn = null; el("ceo-message").value = "";
    }
    const recorded = operations.find(operation => operation.id === lastSteer);
    if (recorded) {
      el("ceo-steer-status").textContent = {
        pending: "Waiting for Pi to acknowledge the steering message.",
        accepted: "Pi accepted the steering message.",
        rejected: "Pi rejected the steering message.",
        not_sent: "The turn ended before the steering message was sent.",
        uncertain: "Pi did not confirm what happened to the steering message."
      }[recorded.state] || "";
    }
    updateComposer();
    renderQueue(queue);
    el("ceo-send").textContent = queue.length || turns.some(turn => !["completed","failed","cancelled"].includes(turn.state))
      ? "Queue message" : "Send message";
    const history = document.createDocumentFragment();
    if (pendingTurn && !pendingTurn.turnId && [...turns, ...queue].some(turn => turn.id === pendingTurn.id)) {
      pendingTurn = null; el("ceo-message").value = ""; updateComposer();
      el("ceo-status").textContent = "Message recorded.";
    }
    if (!turns.length) node("p","Your CEO conversation is ready.",history);
    if (data.truncated) node("p","Showing the 20 most recent turns.",history);
    for (const turn of turns.slice().reverse()) {
      const card = node("article",null,history);
      node("h3","You",card); node("p",turn.text,card);
      node("h3","Goblin CEO",card);
      let response = transcript.get(turn.id);
      if (!response || response.updated !== turn.updated_at_ms || !["completed","failed","cancelled"].includes(turn.state)) {
        const payload = await request("/api/ceo/turns/"+encodeURIComponent(turn.id)+"/messages");
        if (epoch !== ceoEpoch || !ceoAllowed || dashboard.hidden) return;
        response = {...payload, updated:turn.updated_at_ms};
        transcript.set(turn.id,response);
      }
      if (epoch !== ceoEpoch || !ceoAllowed || dashboard.hidden) return;
      node("p",response.text || "Awaiting response.",card);
      node("p",turn.state.replaceAll("_"," ")+(response.truncated?" · excerpt":""),card);
    }
    if (epoch === ceoEpoch && !dashboard.hidden) {
      for (const id of transcript.keys()) if (!turns.some(turn => turn.id === id)) transcript.delete(id);
      el("ceo-history").replaceChildren(history);
    }
  } catch (err) {
    if (epoch !== ceoEpoch) return;
    el("ceo-history").replaceChildren();
    steering = null; updateComposer();
    el("ceo-queue").hidden = true;
    queueSnapshot = "";
    el("ceo-status").textContent = err.message;
    if (err.status === 401 || err.status === 403) { clearDashboard(true); void refresh(); }
  } finally { ceoRefresh = false; }
}
async function submitCeo(steer = false) {
  if (ceoBusy || !ceoAllowed || dashboard.hidden) return;
  if (!pendingTurn) {
    const text = el("ceo-message").value.trim();
    if (!text || (steer && !steering?.available)) return;
    if (!confirm(steer ? "Steer the current CEO turn?" : "Submit this message to your existing CEO?")) return;
    pendingTurn = {id:"mobile-"+crypto.randomUUID(),text,turnId:steer ? steering.turn_id : null};
  }
  const epoch = ceoEpoch;
  ceoBusy = true; updateComposer();
  try {
    const { id, text, turnId } = pendingTurn;
    const path = turnId ? "/api/ceo/turns/"+encodeURIComponent(turnId)+"/steer" : "/api/ceo/queue";
    await request(path,{id,text});
    if (epoch !== ceoEpoch) return;
    if (turnId) lastSteer = id;
    pendingTurn = null; el("ceo-message").value = "";
    el("ceo-status").textContent = turnId ? "Steering request recorded." : "Message recorded.";
  } catch (err) {
    if (epoch !== ceoEpoch) return;
    if ([400, 404, 409].includes(err.status)) {
      pendingTurn = null;
      el("ceo-status").textContent = err.message;
    } else {
      el("ceo-status").textContent = "Submission not confirmed. Reconcile the same message ID before sending another.";
    }
    if (err.status === 401 || err.status === 403) { clearDashboard(true); void refresh(); }
  } finally { ceoBusy = false; updateComposer(); void refreshCeo(); }
}
el("ceo-form").onsubmit = event => { event.preventDefault(); void submitCeo(); };
el("ceo-steer").onclick = () => void submitCeo(true);
el("ceo-message").oninput = updateComposer;
el("ceo-check").onclick = () => { if(confirm("Retry only the same message identity?")) void submitCeo(); };
setInterval(()=>{if(!document.hidden)void refresh();},8000); void refresh();
if("serviceWorker" in navigator) navigator.serviceWorker.register("/sw.js").catch(()=>{});

import { useState } from "react";
import { message, useRemote, useWorkspace } from "../workspace-state";
import { ErrorText, Toolbar } from "./shared";

export function CeoPane() {
  const { api, projects, chats, connected, openProject } = useWorkspace();
  const binding = useRemote("portfolio:ceo", signal => api.ceo(signal), 2500);
  const tasks = useRemote("portfolio:tasks", signal => api.tasks(signal), 2500);
  const [selected, setSelected] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const candidates = chats.flatMap(chat => {
    const project = projects.find(p => p.cwd === chat.cwd);
    return project ? [{ chat, project }] : [];
  });
  const selectedChat = candidates.find(item => item.chat.id === selected);
  const ceo = binding.value;
  const assign = async () => {
    if (!selectedChat) return;
    setBusy(true);
    setError("");
    try {
      await api.bindCeo({project_id: selectedChat.project.id, chat_id: selectedChat.chat.id});
    } catch (err) {
      setError(message(err));
    } finally {
      binding.refresh();
      setBusy(false);
    }
  };
  return <section className="pane scroll-pane" aria-label="Portfolio CEO">
    <Toolbar><strong>Portfolio CEO</strong></Toolbar>
    <div className="attention-content">
      <ErrorText>{error || binding.error || tasks.error}</ErrorText>
      {ceo ? <button className="primary" onClick={() => openProject(ceo.project_id, "chat", ceo.chat_id)}>Open CEO conversation</button>
        : !binding.loading && !binding.error && <div className="compact-form">
          <label>CEO conversation<select value={selected} onChange={e => setSelected(e.target.value)}>
            <option value="">Select a conversation</option>
            {candidates.map(({chat, project}) => <option key={chat.id} value={chat.id}>{project.name} · {chat.title || chat.id}</option>)}
          </select></label>
          <p>This conversation will serve as CEO across projects. Its existing tool permissions still apply.</p>
          <button disabled={!selectedChat || !connected || busy} onClick={() => void assign()}>Assign CEO</button>
        </div>}
      {projects.map(project => {
        const work = tasks.value?.filter(task => task.project_id === project.id);
        return <article className="attention-card" key={project.id}>
          <h3>{project.name}</h3>
          {work && <p>{work.length} tasks · {work.filter(task => ["needs_attention","uncertain"].includes(task.state)).length} need attention</p>}
          <button onClick={() => openProject(project.id, "tasks")}>Open tasks</button>
        </article>;
      })}
    </div>
  </section>;
}

import { useState } from "react";
import type { CatalogItem, TaskRecord } from "../workspace-api";
import { message, useWorkspace } from "../workspace-state";
import { ErrorText } from "./shared";

export function TaskRecovery({ task, profiles, refresh }: { task: TaskRecord; profiles: CatalogItem[]; refresh: () => void }) {
  const { api, connected } = useWorkspace();
  const [profile, setProfile] = useState("");
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const step = task.steps.at(-1);
  if (!step || task.cleanup !== "retained") return null;

  const checkpoint = task.pause;
  const canPause = !checkpoint && ["planning", "implementing", "repairing", "reviewing", "verifying"].includes(task.state) && ["queued", "running"].includes(step.state);
  const canTransfer = task.state === "needs_attention" && checkpoint?.step_id === step.id && !!checkpoint.fingerprint && ["implement", "repair"].includes(step.kind);
  if (!canPause && !canTransfer) return null;

  const submit = async () => {
    setBusy(true);
    setError("");
    try {
      if (canPause) await api.pauseTask(task.id, step.id);
      else if (checkpoint?.fingerprint && profile) await api.transferTask(task.id, step.id, checkpoint.fingerprint, profile);
    } catch (error) {
      setError(message(error));
    } finally {
      refresh();
      setBusy(false);
    }
  };
  return (
    <div className="compact-form">
      {canTransfer && (
        <>
          <label>
            Replacement agent
            <select value={profile} onChange={(event) => setProfile(event.target.value)}>
              <option value="">Choose another agent</option>
              {profiles.filter((item) => Array.isArray(item.capabilities) && item.capabilities.includes("coding")).map((item) => (
                <option key={item.id} value={item.id}>{item.label || item.id}</option>
              ))}
            </select>
          </label>
          <p className="muted small">The new agent keeps this worktree and its edits. Checks and independent review will run again.</p>
        </>
      )}
      <ErrorText>{error}</ErrorText>
      <button disabled={!connected || isBusy || (canTransfer && !profile)} onClick={() => void submit()}>
        {canPause ? (isBusy ? "Pausing" : "Pause task") : (isBusy ? "Transferring" : "Transfer task")}
      </button>
    </div>
  );
}

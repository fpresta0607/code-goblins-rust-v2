import { useEffect, useState } from "react";
import type { Commit, Gate, Merge, Project, Ship } from "../workspace-api";
import {
  completeDelivery,
  deliveryOperation,
  readDelivery,
  releaseRejectedDelivery,
} from "../delivery-journal";
import { message, useViewState, useWorkspace } from "../workspace-state";
import { ErrorText, Status } from "./shared";

export function GitDelivery({
  viewId,
  project,
  gates,
  ship,
  verify,
}: {
  viewId: string;
  project: Project;
  gates: Gate[];
  ship: Ship | null;
  verify: (argv: string[]) => void;
}) {
  const { api, connected } = useWorkspace();
  const [state, patch] = useViewState(`${viewId}:delivery`, {
    branch: "",
    message: "",
    gate: "",
    ready: false,
    commit: null as Commit | null,
    merge: null as Merge | null,
  });
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const passed = gates.filter(
    (gate) =>
      gate.status === "passed" && typeof gate.verified_fingerprint === "string",
  );
  const receipt = passed.find((gate) => gate.id === state.gate) || passed[0];
  const commitCheck =
    receipt?.command ||
    gates.find(
      (gate) => gate.verified_fingerprint === state.commit?.fingerprint,
    )?.command;
  useEffect(() => {
    let cancelled = false;
    const journal = readDelivery(project.id);
    const restore = async () => {
      const [commit, merge] = await Promise.allSettled([
        journal.commit
          ? api.commitStatus(project.id, journal.commit.id)
          : Promise.resolve(null),
        journal.merge
          ? api.mergeStatus(project.id, journal.merge.id)
          : Promise.resolve(null),
      ]);
      if (cancelled) return;
      if (commit.status === "fulfilled" && commit.value) {
        patch({ commit: commit.value });
        if (commit.value.state === "committed")
          completeDelivery(project.id, "commit", commit.value.operation_id);
      }
      if (merge.status === "fulfilled" && merge.value) {
        patch({ merge: merge.value });
        if (["merged", "requested", "head_changed"].includes(merge.value.state))
          completeDelivery(project.id, "merge", merge.value.operation_id);
      }
    };
    void restore();
    return () => {
      cancelled = true;
    };
  }, [api, project.id, viewId]);
  const commit = async () => {
    if (
      !receipt ||
      typeof receipt.verified_fingerprint !== "string" ||
      !window.confirm(
        `Stage all current changes in ${project.name} and commit them on ${state.branch}? The server will check the selected fingerprint again. Run verification after committing.`,
      )
    )
      return;
    setBusy("commit");
    setError("");
    const input = {
      branch: state.branch.trim(),
      message: state.message.trim(),
      expected_fingerprint: receipt.verified_fingerprint,
    };
    try {
      const record = await api.commit(project.id, {
        ...input,
        operation_id: await deliveryOperation(project.id, "commit", input),
      });
      patch({ commit: record });
      if (record.state === "committed")
        completeDelivery(project.id, "commit", record.operation_id);
    } catch (error) {
      await releaseRejectedDelivery(project.id, "commit", error, (id) =>
        api.commitStatus(project.id, id),
      );
      setError(message(error));
    } finally {
      setBusy("");
    }
  };
  const merge = async () => {
    if (
      !ship ||
      !window.confirm(
        `${state.ready ? "Mark the draft ready and " : ""}request a merge for the published pull request? The server will recheck the exact verified HEAD.`,
      )
    )
      return;
    setBusy("merge");
    setError("");
    const input = {
      ship_operation_id: ship.operation_id,
      gate_id: ship.gate_id,
      expected_head: ship.head,
      auto: false as const,
      ready: state.ready,
    };
    try {
      const record = await api.merge(project.id, {
        ...input,
        operation_id: await deliveryOperation(project.id, "merge", input),
      });
      patch({ merge: record });
      if (["merged", "requested", "head_changed"].includes(record.state))
        completeDelivery(project.id, "merge", record.operation_id);
    } catch (error) {
      await releaseRejectedDelivery(project.id, "merge", error, (id) =>
        api.mergeStatus(project.id, id),
      );
      setError(message(error));
    } finally {
      setBusy("");
    }
  };
  const refresh = async (kind: "commit" | "merge") => {
    const id = readDelivery(project.id)[kind]?.id;
    if (!id) return;
    setBusy(kind);
    setError("");
    try {
      if (kind === "commit") {
        const record = await api.commitStatus(project.id, id);
        patch({ commit: record });
        if (record.state === "committed")
          completeDelivery(project.id, kind, id);
      } else {
        const record = await api.mergeStatus(project.id, id);
        patch({ merge: record });
        if (["merged", "requested", "head_changed"].includes(record.state))
          completeDelivery(project.id, kind, id);
      }
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy("");
    }
  };
  return (
    <details className="git-delivery">
      <summary>Commit & merge controls</summary>
      <ErrorText>{error}</ErrorText>
      <form
        className="compact-form"
        onSubmit={(event) => {
          event.preventDefault();
          void commit();
        }}
      >
        <h3>Commit verified changes</h3>
        <label>
          Commit verification receipt
          <select
            aria-label="Commit verification receipt"
            value={receipt?.id || ""}
            onChange={(event) => patch({ gate: event.target.value })}
          >
            <option value="" disabled>
              Select a passed check
            </option>
            {passed.map((gate) => (
              <option value={gate.id} key={gate.id}>
                {gate.command.join(" ")} · {gate.id.slice(-8)}
              </option>
            ))}
          </select>
        </label>
        <label>
          Branch
          <input
            value={state.branch}
            onChange={(event) => patch({ branch: event.target.value })}
            placeholder="goblins/my-change"
            required
          />
        </label>
        <label>
          Commit message
          <input
            value={state.message}
            onChange={(event) => patch({ message: event.target.value })}
            placeholder="Add project settings"
            required
          />
        </label>
        <p className="muted small">
          Stages all current changes. A commit changes HEAD, so verify again
          before creating a pull request.
        </p>
        <button className="primary" disabled={!connected || !!busy || !receipt}>
          Stage and commit
        </button>
      </form>
      {state.commit && (
        <div className="operation-result">
          <div className="result-title">
            <strong>Commit</strong>
            <Status value={state.commit.state} />
          </div>
          <ErrorText>{state.commit.error}</ErrorText>
          {state.commit.head && (
            <p className="muted small">HEAD {state.commit.head.slice(0, 12)}</p>
          )}
          {state.commit.state === "committed" ? (
            <button
              onClick={() => commitCheck && verify(commitCheck)}
              disabled={!commitCheck}
            >
              Verify committed changes
            </button>
          ) : (
            <p className="callout">
              Inspect the repository before any further commit action.
            </p>
          )}
          <button onClick={() => void refresh("commit")} disabled={!!busy}>
            Refresh commit result
          </button>
        </div>
      )}
      <form
        className="compact-form merge-form"
        onSubmit={(event) => {
          event.preventDefault();
          void merge();
        }}
      >
        <h3>Merge published work</h3>
        {ship?.state === "created" ? (
          <>
            <p className="muted small">
              Exact published HEAD: {ship.head.slice(0, 12)}
            </p>
            <label className="check">
              <input
                type="checkbox"
                checked={state.ready}
                onChange={(event) => patch({ ready: event.target.checked })}
              />
              Mark the draft PR ready for review
            </label>
            <button
              className="primary"
              disabled={
                !connected ||
                !!busy ||
                (!!state.merge &&
                  state.merge.head === ship.head &&
                  state.merge.state !== "head_changed")
              }
            >
              Request merge
            </button>
          </>
        ) : (
          <p className="muted small">
            Create a draft pull request from a fresh verification receipt first.
          </p>
        )}
      </form>
      {state.merge && (
        <div className="operation-result">
          <div className="result-title">
            <strong>Merge</strong>
            <Status value={state.merge.state} />
          </div>
          <ErrorText>{state.merge.error}</ErrorText>
          {state.merge.state === "requested" && (
            <p className="muted small">
              GitHub accepted the merge request. It may be waiting in the
              repository's merge queue; a merged result has not been confirmed.
            </p>
          )}
          {state.merge.state === "uncertain" && (
            <p className="callout">
              The outcome is unknown. Inspect the pull request before another
              merge action.
            </p>
          )}
          {state.merge.state === "head_changed" && (
            <p className="callout">
              The branch changed. Verify the new HEAD before requesting a merge.
            </p>
          )}
          <button onClick={() => void refresh("merge")} disabled={!!busy}>
            Refresh merge result
          </button>
        </div>
      )}
    </details>
  );
}

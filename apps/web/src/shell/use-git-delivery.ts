import { useState } from "react";
import type { Changes, Gate, ProjectClient } from "../project-api";
import type { DeliveryView, OutcomeView } from "../ui/git/git-types";
import { useOperationPress } from "../use-operation-press";
import { deliveryRefusal, deliveryStep, isUnsettled, outcomeLine, type MergeOutcome, type Outcome, type ShipOutcome } from "./git-model";

type Delivered = { ship: ShipOutcome | null; merge: MergeOutcome | null; last: Outcome | null };
type DeliveryScope = "commit" | "ship" | "merge";

export function useGitDelivery(client: ProjectClient, projectId: string, changes: Changes | null, hasChanges: boolean, gates: readonly Gate[], onDelivered: () => void) {
  const operation = useOperationPress<DeliveryScope>();
  const [delivered, setDelivered] = useState<Delivered>({ ship: null, merge: null, last: null });
  const step = !changes || (delivered.last && isUnsettled(delivered.last)) ? null : deliveryStep(changes, hasChanges, gates, delivered.ship, delivered.merge);
  const record = (outcome: Outcome) => {
    setDelivered((current) => ({
      ship: outcome.kind === "ship" ? outcome : current.ship,
      merge: outcome.kind === "merge" ? outcome : current.merge,
      last: outcome,
    }));
    onDelivered();
  };

  const commit = (branch: string, message: string) => {
    if (step?.kind !== "commit") return;
    const { fingerprint } = step;
    void operation.press({ key: `commit:${projectId}:${branch}:${message}:${fingerprint}`, scope: "commit" }, async (operationId) => {
      const result = await client.commit(projectId, { operation_id: operationId, branch, message, expected_fingerprint: fingerprint });
      record({ kind: "commit", state: result.state, branch: result.branch, head: result.head, error: result.error });
    });
  };
  const ship = (title: string) => {
    if (step?.kind !== "ship") return;
    const { gateId } = step;
    void operation.press({ key: `ship:${projectId}:${gateId}:${title}`, scope: "ship" }, async (operationId) => {
      const result = await client.ship(projectId, { operation_id: operationId, gate_id: gateId, title });
      record({ kind: "ship", operationId: result.operation_id, state: result.state, head: result.head, url: result.url, error: result.error });
    });
  };
  const merge = () => {
    if (step?.kind !== "merge") return;
    const { gateId, shipOperationId, head } = step;
    void operation.press({ key: `merge:${projectId}:${shipOperationId}:${head}`, scope: "merge" }, async (operationId) => {
      const result = await client.merge(projectId, { operation_id: operationId, ship_operation_id: shipOperationId, gate_id: gateId, expected_head: head });
      record({ kind: "merge", state: result.state, head: result.head, error: result.error });
    });
  };

  const view: DeliveryView | null = step && (step.kind === "merge" ? { kind: "merge" } : step.kind === "ship" ? { kind: "ship", branch: step.branch } : { kind: "commit", branch: step.branch });
  const outcome: OutcomeView | null = delivered.last && outcomeLine(delivered.last);
  return { step: view, outcome, isBusy: operation.busy !== null, failure: operation.failure ? deliveryRefusal(operation.failure.message) : undefined, commit, ship, merge };
}

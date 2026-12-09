import { useState } from "react";
import type { IconName } from "../../Icon";
import { Keycap } from "../keycap";
import { ListGroup } from "../list-group";
import { StateLine } from "../state-line";
import { TextField } from "../text-field";
import type { DeliveryView } from "./git-types";

const STEPS: Readonly<Record<DeliveryView["kind"], { label: string; icon: IconName }>> = {
  commit: { label: "Commit", icon: "commit" },
  ship: { label: "Ship", icon: "pull-request" },
  merge: { label: "Merge", icon: "merge" },
};

type DeliveryFormProps = {
  step: DeliveryView;
  isBusy: boolean;
  failure?: string;
  onCommit: (branch: string, message: string) => void;
  onShip: (title: string) => void;
  onMerge: () => void;
};

export function DeliveryForm({ step, isBusy, failure, onCommit, onShip, onMerge }: DeliveryFormProps) {
  const [branch, setBranch] = useState("");
  const [text, setText] = useState("");
  const chosenBranch = step.kind === "commit" ? (step.branch ?? branch.trim()) : "";
  const canSend = !isBusy && (step.kind === "merge" || (text.trim() !== "" && (step.kind === "ship" || chosenBranch !== "")));
  const send = () => {
    if (!canSend) return;
    if (step.kind === "commit") onCommit(chosenBranch, text.trim());
    else if (step.kind === "ship") onShip(text.trim());
    else onMerge();
  };
  const branchShown = step.kind === "merge" ? null : step.branch;
  return (
    <ListGroup label={STEPS[step.kind].label} data-feature="git-delivery">
      <div className="grid gap-2">
        {step.kind === "commit" && step.branch === null && <TextField icon="repo" label="New branch" value={branch} onChange={setBranch} onEnter={send} />}
        {step.kind !== "merge" && <TextField icon={step.kind === "commit" ? "edit" : "pull-request"} label={step.kind === "commit" ? "Message" : "Title"} value={text} onChange={setText} onEnter={send} />}
        {failure && <StateLine kind="error" text={failure} />}
        <div className="flex flex-wrap items-center justify-end gap-2">
          {branchShown && <span className="mr-auto font-mono text-xs text-muted wrap-anywhere">{branchShown}</span>}
          <Keycap icon={STEPS[step.kind].icon} disabled={!canSend} onClick={send}>
            {STEPS[step.kind].label}
          </Keycap>
        </div>
      </div>
    </ListGroup>
  );
}

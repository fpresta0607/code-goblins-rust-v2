import { useState } from "react";
import { holdReason, MAX_TEXT_BYTES } from "../../merge-train-api";
import { byteLength } from "../../overlap-api";
import { IconButton } from "../icon-button";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { TextField } from "../text-field";
import type { HoldControl } from "./train-types";

type TrainControlProps = { projectId: string; isHeld: boolean; control: HoldControl };

export function TrainControl({ projectId, isHeld, control }: TrainControlProps) {
  const [isEditing, setEditing] = useState(false);
  const [reason, setReason] = useState("");
  const isBusy = control.busyProjectId !== null;
  const isValid = isHeld || holdReason.safeParse(reason.trim()).success;
  const failure = control.failure?.scope === projectId ? control.failure.message : null;
  const close = () => {
    setEditing(false);
    setReason("");
  };
  const submit = async () => {
    if (isBusy || !isValid) return;
    if (await control.setHold(projectId, isHeld ? null : reason.trim())) close();
  };

  if (control.busyProjectId === projectId) return <StateLine kind="loading" text={isHeld ? "Releasing" : "Holding"} />;
  if (!isEditing) {
    return (
      <div className="flex justify-end">
        <IconButton icon={isHeld ? "play" : "pause"} label={isHeld ? "Release train" : "Hold train"} disabled={isBusy} onClick={() => setEditing(true)} />
      </div>
    );
  }
  return (
    <div
      className="grid min-w-0 gap-1"
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.stopPropagation();
          close();
        }
      }}
    >
      {!isHeld && <TextField icon="pause" label="Hold reason" autoFocus value={reason} onChange={setReason} onEnter={submit} />}
      {!isValid && reason.trim() && <StateLine kind="error" text={byteLength(reason.trim()) > MAX_TEXT_BYTES ? "Reason exceeds 1024 bytes" : "Invalid hold reason"} />}
      {failure && <StateLine kind="error" text={failure} />}
      <div className="flex flex-wrap justify-end gap-1">
        <TextButton autoFocus={isHeld} onClick={close}>
          Cancel
        </TextButton>
        <TextButton disabled={isBusy || !isValid} onClick={submit}>
          {isHeld ? "Release" : "Hold"}
        </TextButton>
      </div>
    </div>
  );
}

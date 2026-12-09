import { useState, type KeyboardEvent } from "react";
import { Icon } from "../Icon";
import type { PhoneListener } from "../phone-api";
import { CardFoot } from "../ui/cards/card-foot";
import { StateLine } from "../ui/state-line";
import { TextButton } from "../ui/text-button";
import { readOriginEntry, readPortEntry } from "./phone-model";

type PhoneAddressFormProps = {
  listener: PhoneListener;
  failure: string;
  isBusy: boolean;
  onSave: (origin: string, port: number) => void;
  onCancel: () => void;
};

const FIELD_CLASSES = "field-frame flex h-control-lg items-center gap-2 rounded-control bg-sunk px-3 text-muted";
const INPUT_CLASSES = "min-w-0 flex-1 font-mono text-text placeholder:text-muted";

export function PhoneAddressForm({ listener, failure, isBusy, onSave, onCancel }: PhoneAddressFormProps) {
  const [address, setAddress] = useState(listener.origin ?? "");
  const [port, setPort] = useState(String(listener.port));
  const [problem, setProblem] = useState("");

  const save = () => {
    const entry = readOriginEntry(address);
    if (entry.kind === "refused") return setProblem(entry.problem);
    const chosenPort = readPortEntry(port);
    if (chosenPort === null) return setProblem("Not a port");
    setProblem("");
    onSave(entry.origin, chosenPort);
  };
  const saveOnEnter = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key !== "Enter") return;
    event.preventDefault();
    save();
  };
  const shownProblem = problem || failure;

  return (
    <form
      aria-label="Phone address"
      data-feature="phone-setup"
      onSubmit={(event) => {
        event.preventDefault();
        save();
      }}
      className="grid gap-2 pb-2"
    >
      <div className={FIELD_CLASSES}>
        <Icon name="globe" className="flex-none" />
        <input
          inputMode="url"
          aria-label="Address"
          placeholder="https://"
          value={address}
          autoFocus
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => setAddress(event.target.value)}
          onKeyDown={saveOnEnter}
          className={INPUT_CLASSES}
        />
      </div>
      <div className={FIELD_CLASSES}>
        <Icon name="plug" className="flex-none" />
        <input
          inputMode="numeric"
          aria-label="Port"
          placeholder="Port"
          value={port}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => setPort(event.target.value)}
          onKeyDown={saveOnEnter}
          className={INPUT_CLASSES}
        />
      </div>
      {shownProblem && <StateLine kind="error" text={shownProblem} />}
      <CardFoot>
        <TextButton onClick={onCancel}>Cancel</TextButton>
        <span className="flex-1" />
        <TextButton disabled={isBusy} onClick={save}>
          Save
        </TextButton>
      </CardFoot>
    </form>
  );
}

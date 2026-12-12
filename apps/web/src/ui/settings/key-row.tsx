import { useState } from "react";
import type { ProviderKey } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { failureMessage } from "../loadable";
import { RemoveButton } from "../remove-button";
import { SecretField } from "../secret-field";
import { keyDetail, spendingLimit } from "../secret-mask";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";

type KeyRowProps = {
  providerKey: ProviderKey;
  /** Opens the entry field from the start, without taking focus. */
  isEntryOpen?: boolean;
  onSave: (secret: string) => Promise<void>;
  onRemove: () => void;
};

/** One provider key: its logo, its name and mask, what it is used for, and replace and remove.
    The key is typed into a password field and is never shown again. */
export function KeyRow({ providerKey, isEntryOpen = false, onSave, onRemove }: KeyRowProps) {
  const [entry, setEntry] = useState<"closed" | "seeded" | "opened">(isEntryOpen ? "seeded" : "closed");
  const [isSaving, setIsSaving] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const message = providerKey.failure ?? failure;
  const save = (secret: string) => {
    setFailure(null);
    setIsSaving(true);
    onSave(secret)
      .then(
        () => setEntry("closed"),
        (error: unknown) => setFailure(`Not saved: ${failureMessage(error)}`),
      )
      .finally(() => setIsSaving(false));
  };
  return (
    <>
      <AccountLine harness={providerKey.provider} name={providerKey.provider_name} detail={`${keyDetail(providerKey)}. ${spendingLimit(providerKey.provider_name)}`}>
        <TextButton aria-label={providerKey.is_set ? `Replace ${providerKey.provider_name} key` : `Add key for ${providerKey.provider_name}`} onClick={() => setEntry("opened")}>
          {providerKey.is_set ? "Replace" : "Add key"}
        </TextButton>
        {providerKey.is_set && <RemoveButton label={`Remove ${providerKey.provider_name} key`} onRemove={onRemove} />}
      </AccountLine>
      {entry !== "closed" && (
        <SecretField
          label={`${providerKey.provider_name} key`}
          shouldFocus={entry === "opened"}
          isBusy={isSaving}
          onSubmit={save}
          onCancel={() => {
            setEntry("closed");
            setFailure(null);
          }}
        />
      )}
      {message && <StateLine kind="error" text={message} />}
    </>
  );
}

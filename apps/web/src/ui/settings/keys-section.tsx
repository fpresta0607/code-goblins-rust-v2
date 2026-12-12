import type { ProviderKey } from "../../settings-api";
import { EmptyState } from "../empty-state";
import { emptyPanel, type NextSteps } from "../empty-panels";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { KeyRow } from "./key-row";

type KeysSectionProps = {
  steps?: NextSteps;
  keys: Loadable<readonly ProviderKey[]>;
  failure?: string;
  /** The provider whose entry field starts open. */
  openProvider?: string;
  onSave: (provider: string, secret: string) => Promise<void>;
  onRemove: (provider: string) => void;
  onRetry: () => void;
};

export function KeysSection({ keys, steps, failure, openProvider, onSave, onRemove, onRetry }: KeysSectionProps) {
  if (keys.status === "ready" && keys.data.length === 0 && !failure) return <EmptyState {...emptyPanel("keys", steps)} />;
  return (
    <>
      <Loaded state={keys} unavailable="Keys are not reported yet" onRetry={onRetry}>
        {(list) =>
          list.map((providerKey) => (
            <div key={providerKey.provider} data-setting={`key:${providerKey.provider}`}>
              <KeyRow
                providerKey={providerKey}
                isEntryOpen={providerKey.provider === openProvider}
                onSave={(secret) => onSave(providerKey.provider, secret)}
                onRemove={() => onRemove(providerKey.provider)}
              />
            </div>
          ))
        }
      </Loaded>
      {failure && <StateLine kind="error" text={failure} />}
    </>
  );
}

import type { ProviderKey } from "../../settings-api";
import { FactList } from "../cards/fact-list";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { KeyRow } from "./key-row";

type KeysSectionProps = {
  keys: Loadable<readonly ProviderKey[]>;
  failure?: string;
  /** The provider whose entry field starts open. */
  openProvider?: string;
  onSave: (provider: string, secret: string) => Promise<void>;
  onRemove: (provider: string) => void;
  onRetry: () => void;
};

export function KeysSection({ keys, failure, openProvider, onSave, onRemove, onRetry }: KeysSectionProps) {
  return (
    <ListGroup label="Keys">
      <Loaded state={keys} unavailable="Keys are not reported yet" onRetry={onRetry}>
        {(list) =>
          list.length === 0 ? (
            <StateLine kind="note" text="No keys needed yet" />
          ) : (
            list.map((providerKey) => (
              <KeyRow
                key={providerKey.provider}
                providerKey={providerKey}
                isEntryOpen={providerKey.provider === openProvider}
                onSave={(secret) => onSave(providerKey.provider, secret)}
                onRemove={() => onRemove(providerKey.provider)}
              />
            ))
          )
        }
      </Loaded>
      {failure && <StateLine kind="error" text={failure} />}
      {keys.status !== "unavailable" && <FactList facts={[{ icon: "shield", text: "Keys stay in your keychain. Goblins never see them." }]} />}
    </ListGroup>
  );
}

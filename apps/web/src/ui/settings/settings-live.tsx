import { useMemo, type ReactNode } from "react";
import { createSettingsClient } from "../../settings-api";
import { DecisionModelLive } from "./decision-model-live";
import { SettingsPanel } from "./settings-panel";
import { useSettings } from "./use-settings";

type SettingsLiveProps = {
  token: string;
  onOpenTerminal: (sessionId: string) => void;
  children?: ReactNode;
};

/** The Settings tile's body on the running engine. */
export function SettingsLive({ token, onOpenTerminal, children }: SettingsLiveProps) {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const settings = useSettings(client, onOpenTerminal);
  return (
    <SettingsPanel {...settings} decisionModel={<DecisionModelLive token={token} />}>
      {children}
    </SettingsPanel>
  );
}

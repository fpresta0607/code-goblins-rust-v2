import { useMemo, type ReactNode } from "react";
import { createSettingsClient } from "../../settings-api";
import { SettingsPanel } from "./settings-panel";
import { useSettings } from "./use-settings";

type SettingsLiveProps = {
  token: string;
  onOpenTerminal: (sessionId: string) => void;
  decisionModel?: ReactNode;
  children?: ReactNode;
};

/** The Settings tile's body on the running engine. */
export function SettingsLive({ token, onOpenTerminal, decisionModel, children }: SettingsLiveProps) {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const settings = useSettings(client, onOpenTerminal);
  return (
    <SettingsPanel {...settings} decisionModel={decisionModel}>
      {children}
    </SettingsPanel>
  );
}

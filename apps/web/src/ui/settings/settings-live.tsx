import { useMemo, type ComponentProps } from "react";
import { createSettingsClient } from "../../settings-api";
import { SettingsPanel } from "./settings-panel";
import { useSettings } from "./use-settings";

type SettingsLiveProps = Pick<ComponentProps<typeof SettingsPanel>, "section" | "onSectionChange" | "slots" | "steps"> & {
  token: string;
  onOpenTerminal: (sessionId: string) => void;
};

/** The Settings tile's body on the running engine. */
export function SettingsLive({ token, onOpenTerminal, ...shown }: SettingsLiveProps) {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const settings = useSettings(client, onOpenTerminal);
  return <SettingsPanel {...settings} {...shown} />;
}

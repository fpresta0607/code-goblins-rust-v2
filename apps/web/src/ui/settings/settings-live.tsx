import { useMemo } from "react";
import { createSettingsClient } from "../../settings-api";
import { SettingsPanel } from "./settings-panel";
import { useSettings } from "./use-settings";

/** The Settings tile's body on the running engine. */
export function SettingsLive({ token }: { token: string }) {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const settings = useSettings(client);
  return <SettingsPanel {...settings} />;
}

import { useMemo, type ReactNode } from "react";
import { createSettingsClient } from "../../settings-api";
import { SettingsPanel } from "./settings-panel";
import { useSettings } from "./use-settings";

type SettingsLiveProps = {
  token: string;
  /** Groups the application adds under the engine's own, such as the theme. */
  children?: ReactNode;
};

/** The Settings tile's body on the running engine. */
export function SettingsLive({ token, children }: SettingsLiveProps) {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const settings = useSettings(client);
  return <SettingsPanel {...settings}>{children}</SettingsPanel>;
}

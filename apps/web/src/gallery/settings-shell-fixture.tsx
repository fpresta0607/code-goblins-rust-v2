import { useState } from "react";
import type { Theme } from "../theme";
import { AboutLinks } from "../ui/settings/about-links";
import { GeneralSection } from "../ui/settings/general-section";
import { NotificationsRow } from "../ui/settings/notifications-row";
import { noop } from "./fixtures";

/** General as the app puts it into Settings, with the theme and quiet shows held here. */
export function GeneralFixture() {
  const [theme, setTheme] = useState<Theme>("night");
  const [isQuiet, setIsQuiet] = useState(false);
  return <GeneralSection theme={theme} onThemeChange={setTheme} isQuiet={isQuiet} onQuietChange={setIsQuiet} />;
}

export const SHELL_SLOTS = {
  general: <GeneralFixture />,
  alerts: <NotificationsRow state="default" onTurnOn={noop} />,
  about: <AboutLinks releaseVersion="2.0.0" onWhatsNew={noop} onHelp={noop} onClassicWorkspace={noop} />,
};

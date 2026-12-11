import { useState } from "react";
import type { Theme } from "../theme";
import { AboutLinks } from "../ui/settings/about-links";
import { DEFAULT_COMPOSER_PREFERENCES } from "../composer-preferences";
import type { TextZoom } from "../text-zoom";
import { ChatRows } from "../ui/settings/chat-rows";
import { GeneralSection } from "../ui/settings/general-section";
import { NotificationsRow } from "../ui/settings/notifications-row";
import { noop } from "./fixtures";

export function GeneralFixture() {
  const [theme, setTheme] = useState<Theme>("night");
  const [isQuiet, setIsQuiet] = useState(false);
  const [preferences, setPreferences] = useState(DEFAULT_COMPOSER_PREFERENCES);
  const [textZoom, setTextZoom] = useState<TextZoom>(0);
  return (
    <GeneralSection theme={theme} onThemeChange={setTheme} isQuiet={isQuiet} onQuietChange={setIsQuiet}>
      <ChatRows preferences={preferences} onPreferencesChange={setPreferences} textZoom={textZoom} onTextZoomChange={setTextZoom} />
    </GeneralSection>
  );
}

export const SHELL_SLOTS = {
  general: <GeneralFixture />,
  alerts: <NotificationsRow state="default" onTurnOn={noop} />,
  about: <AboutLinks releaseVersion="2.0.0" onWhatsNew={noop} onHelp={noop} onClassicWorkspace={noop} />,
};

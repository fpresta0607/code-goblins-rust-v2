import { useEffect, useState, useSyncExternalStore } from "react";
import { Icon } from "../Icon";
import { applyTextZoom, persistTextZoom, readTextZoom, subscribeTextZoom, type TextZoom } from "../text-zoom";
import { failureMessage } from "../ui/loadable";
import { AboutLinks } from "../ui/settings/about-links";
import { ChatRows } from "../ui/settings/chat-rows";
import { GeneralSection } from "../ui/settings/general-section";
import { NotificationsRow, type NotificationsState } from "../ui/settings/notifications-row";
import { SettingsLive } from "../ui/settings/settings-live";
import { persistSettingsSection, type SettingsSectionId } from "../ui/settings-sections";
import { DecisionModelSettings } from "./decision-model-settings";
import { PhoneSettings } from "./phone-settings";
import { PREFERENCES } from "./preferences";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";
import { setComposerPreferences, useComposerPreferences } from "./use-composer-preferences";

function followTextZoom(listener: () => void): () => void {
  const stop = subscribeTextZoom(listener);
  window.addEventListener("storage", listener);
  return () => {
    stop();
    window.removeEventListener("storage", listener);
  };
}

/** Settings on the running engine, with what the shell itself owns put into their sections. */
export function SettingsTile({ tileId, section }: { tileId: string; section: SettingsSectionId | null }) {
  const { token, theme, setTheme, tiles, shows, showsClient, refresh, whatsNew, setUpCeo, newQuest } = useShell();
  const [notifications, setNotifications] = useState<NotificationsState>(() => ("Notification" in window ? Notification.permission : "unsupported"));
  const [showsFailure, setShowsFailure] = useState("");
  const sendKeys = useComposerPreferences();
  const textZoom = useSyncExternalStore(followTextZoom, () => readTextZoom(PREFERENCES));
  const changeTextZoom = (zoom: TextZoom) => {
    applyTextZoom(zoom, document.documentElement);
    persistTextZoom(zoom, PREFERENCES);
  };
  const setQuiet = (quiet: boolean) => {
    setShowsFailure("");
    showsClient.setQuiet(quiet).then(refresh, (error: unknown) => setShowsFailure(failureMessage(error)));
  };
  useEffect(() => {
    if (section !== null) persistSettingsSection(section, PREFERENCES);
  }, [section]);
  const showSection = (next: SettingsSectionId | null) => {
    persistSettingsSection(next, PREFERENCES);
    tiles.open({ kind: "settings", section: next }, tileId);
  };

  return (
    <TileFrame tileId={tileId} data-feature="settings" lead={<Icon name="settings" />} name="Settings">
      <SettingsLive
        token={token}
        section={section}
        onSectionChange={showSection}
        onOpenTerminal={(sessionId) => tiles.open({ kind: "terminal", sessionId }, tileId)}
        steps={{
          "set-up-ceo": setUpCeo,
          "open-connections": () => tiles.open({ kind: "connections", connectorId: null }, tileId),
          "open-agents": () => showSection("agents"),
          "new-quest": newQuest,
        }}
        slots={{
          general: (
            <GeneralSection theme={theme} onThemeChange={setTheme} isQuiet={shows?.isQuiet ?? null} failure={showsFailure} onQuietChange={setQuiet}>
              <ChatRows preferences={sendKeys} onPreferencesChange={setComposerPreferences} textZoom={textZoom} onTextZoomChange={changeTextZoom} />
            </GeneralSection>
          ),
          alerts: <NotificationsRow state={notifications} onTurnOn={() => void Notification.requestPermission().then(setNotifications)} />,
          "decision-model": <DecisionModelSettings />,
          phone: <PhoneSettings />,
          about: (
            <AboutLinks
              releaseVersion={whatsNew.note?.version ?? null}
              onWhatsNew={whatsNew.open}
              onHelp={() => tiles.open({ kind: "help" }, tileId)}
              onClassicWorkspace={() => {
                window.location.hash = "#legacy";
              }}
            />
          ),
        }}
      />
    </TileFrame>
  );
}

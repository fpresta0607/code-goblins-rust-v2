import type { IconName } from "../Icon";

type Setting = {
  target: string;
  name: string;
  line?: string;
  words: string;
  isListedElsewhere?: boolean;
};

type Section = { id: string; label: string; icon: IconName; words: string; settings: readonly Setting[] };

export const SETTINGS_GROUPS = [
  {
    title: "Preferences",
    sections: [
      {
        id: "general",
        label: "General",
        icon: "settings",
        words: "preferences",
        settings: [
          { target: "theme", name: "Theme", line: "The colors the app is drawn in", words: "appearance night light dark color" },
          { target: "quiet-shows", name: "Quiet shows", line: "Keeps goblin work out of the CEO chat", words: "mute interruptions" },
          { target: "send-key", name: "Send key", line: "The key that sends a message", words: "enter ctrl keyboard shortcut composer newline" },
          { target: "follow-up", name: "Follow-ups", line: "What the send key does while a goblin works", words: "queue send now steer interrupt composer" },
          { target: "text-size", name: "Text size", line: "How large chat messages are drawn", words: "zoom font larger smaller" },
        ],
      },
      {
        id: "alerts",
        label: "Alerts",
        icon: "bell",
        words: "",
        settings: [{ target: "notifications", name: "Notifications", line: "A desktop notice for each new card", words: "desktop bell" }],
      },
    ],
  },
  {
    title: "Agents",
    sections: [
      {
        id: "agents",
        label: "Agents",
        icon: "sparkle",
        words: "accounts sign in install harness models provider",
        settings: [
          { target: "agent-model", name: "Model", line: "A new goblin of this agent starts on it", words: "default price" },
          { target: "agent-effort", name: "Effort", line: "How hard a new goblin of this agent thinks", words: "default reasoning thinking level" },
          { target: "more-agents", name: "More agents", words: "add agent registry" },
        ],
      },
      {
        id: "ceo",
        label: "CEO",
        icon: "crown",
        words: "",
        settings: [{ target: "ceo-runner", name: "Runner", line: "The agent and model that run the CEO", words: "who runs harness model" }],
      },
      { id: "keys", label: "Keys", icon: "key", words: "api secret keychain", settings: [] },
      {
        id: "decision-model",
        label: "Decision model",
        icon: "arrange",
        words: "router briefs",
        settings: [
          { target: "decision-switch", name: "Sorting", line: "A small model helps sort new work", words: "on off turn" },
          { target: "decision-model-choice", name: "Model", line: "The model that sorts each item", words: "automatic price" },
          { target: "decision-cap", name: "Daily cap", line: "The most calls in 24 hours", words: "limit calls" },
          { target: "decision-ceiling", name: "Price ceiling", line: "The highest price per million tokens", words: "cost limit" },
        ],
      },
    ],
  },
  {
    title: "Projects",
    sections: [
      { id: "variables", label: "Variables", icon: "lock", words: "environment env secret scope", settings: [] },
      { id: "connectors", label: "Connectors", icon: "plug", words: "connections mcp tools integrations", settings: [] },
      { id: "playbooks", label: "Playbooks", icon: "task", words: "workflows graphs", settings: [] },
    ],
  },
  {
    title: "This computer",
    sections: [
      { id: "phone", label: "Phone", icon: "phone", words: "pairing devices qr mobile tailscale", settings: [] },
      {
        id: "storage",
        label: "Storage",
        icon: "drive",
        words: "disk space cache clear cleanup",
        settings: [
          { target: "storage-limit", name: "Storage limit", line: "Rebuildable data is cleared past this", words: "disk cache" },
          { target: "back-up", name: "Back up", line: "Copies engine data to a new folder", words: "backup copy snapshot save" },
          { target: "restore", name: "Restore", line: "Quit Goblins, then run this in a terminal", words: "backup recover" },
          { target: "uninstall", name: "Uninstall", line: "Quit Goblins, run this, then remove the package", words: "remove backup package" },
        ],
      },
      { id: "diagnostics", label: "Diagnostics", icon: "gauge", words: "doctor health engine runtime routing", settings: [] },
      {
        id: "about",
        label: "About",
        icon: "question",
        words: "",
        settings: [
          { target: "version", name: "Version", words: "updates release" },
          { target: "auto-update", name: "Auto update", line: "Updates agents and connectors when idle", words: "automatic updates" },
          { target: "whats-new", name: "What's new", words: "release notes changelog" },
          { target: "help", name: "Help", words: "shortcuts", isListedElsewhere: true },
          { target: "classic-workspace", name: "Classic workspace", words: "legacy old" },
        ],
      },
    ],
  },
] as const satisfies readonly { title: string; sections: readonly Section[] }[];

type ListedSection = (typeof SETTINGS_GROUPS)[number]["sections"][number];

export type SettingsSectionId = ListedSection["id"];

export type SettingRowId = Extract<ListedSection["settings"][number], { line: string }>["target"];

export const SECTIONS: readonly (Section & { id: SettingsSectionId })[] = SETTINGS_GROUPS.flatMap((group): readonly ListedSection[] => group.sections);

export function settingsSection(id: SettingsSectionId): Section {
  const section = SECTIONS.find((listed) => listed.id === id);
  if (!section) throw new Error(`No settings section ${id}`);
  return section;
}

export function settingRow(target: SettingRowId): { id: SettingRowId; name: string; line: string } {
  const setting = SECTIONS.flatMap((section) => section.settings).find((listed) => listed.target === target);
  if (!setting?.line) throw new Error(`No setting row ${target}`);
  return { id: target, name: setting.name, line: setting.line };
}

export const SETTINGS_SECTION_STORAGE_KEY = "goblins-settings-section";

export function isSettingsSection(value: unknown): value is SettingsSectionId {
  return SECTIONS.some((section) => section.id === value);
}

export function readSettingsSection(storage: Pick<Storage, "getItem">): SettingsSectionId | null {
  const stored = storage.getItem(SETTINGS_SECTION_STORAGE_KEY);
  return isSettingsSection(stored) ? stored : null;
}

export function persistSettingsSection(section: SettingsSectionId | null, storage: Pick<Storage, "setItem">): void {
  storage.setItem(SETTINGS_SECTION_STORAGE_KEY, section ?? "");
}

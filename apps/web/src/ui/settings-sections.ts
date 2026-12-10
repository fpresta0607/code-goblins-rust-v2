import type { IconName } from "../Icon";

type Setting = {
  /** Names its row, as data-setting. */
  target: string;
  name: string;
  /** What the setting does, in one short line. Set on a setting drawn as a setting row. */
  line?: string;
  /** Other words the search finds it by. */
  words: string;
  /** The launcher already lists this under its own name. */
  isListedElsewhere?: boolean;
};

type Section = { id: string; label: string; icon: IconName; words: string; settings: readonly Setting[] };

/** Every section and setting. A new one is one entry here: the list, the search and the rows all read it. */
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
        settings: [{ target: "more-agents", name: "More agents", words: "add agent registry" }],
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
        settings: [{ target: "storage-limit", name: "Storage limit", line: "Rebuildable data is cleared past this", words: "disk cache" }],
      },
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

/** The settings that are drawn as a setting row. */
export type SettingRowId = Extract<ListedSection["settings"][number], { line: string }>["target"];

export const SECTIONS: readonly (Section & { id: SettingsSectionId })[] = SETTINGS_GROUPS.flatMap((group): readonly ListedSection[] => group.sections);

export function settingsSection(id: SettingsSectionId): Section {
  const section = SECTIONS.find((listed) => listed.id === id);
  if (!section) throw new Error(`No settings section ${id}`);
  return section;
}

/** What a setting row shows of its entry. */
export function settingRow(target: SettingRowId): { id: SettingRowId; name: string; line: string } {
  const setting = SECTIONS.flatMap((section) => section.settings).find((listed) => listed.target === target);
  if (!setting?.line) throw new Error(`No setting row ${target}`);
  return { id: target, name: setting.name, line: setting.line };
}

export const SETTINGS_SECTION_STORAGE_KEY = "goblins-settings-section";

export function isSettingsSection(value: unknown): value is SettingsSectionId {
  return SECTIONS.some((section) => section.id === value);
}

/** The section left open, or null when the list was showing. */
export function readSettingsSection(storage: Pick<Storage, "getItem">): SettingsSectionId | null {
  const stored = storage.getItem(SETTINGS_SECTION_STORAGE_KEY);
  return isSettingsSection(stored) ? stored : null;
}

export function persistSettingsSection(section: SettingsSectionId | null, storage: Pick<Storage, "setItem">): void {
  storage.setItem(SETTINGS_SECTION_STORAGE_KEY, section ?? "");
}

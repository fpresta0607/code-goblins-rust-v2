import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { agentList } from "../agent-list";
import { TwoPane } from "../two-pane";
import { SettingsNav } from "./settings-nav";
import { agentEntries, SETTINGS_ENTRIES, searchSettings, type SettingsEntry } from "../settings-search";
import { SettingsSectionBody, type SettingsBodyProps } from "./settings-section-body";
import { settingsSection, type SettingsSectionId } from "../settings-sections";

type SettingsPanelProps = SettingsBodyProps & {
  /** The open section, or null for the list. A wide tile shows the first section beside it then. */
  section: SettingsSectionId | null;
  onSectionChange: (section: SettingsSectionId | null) => void;
};

/** Where focus goes once the section has changed, when what held it is no longer shown. */
type FocusAfter = { kind: "heading" } | { kind: "nav"; section: SettingsSectionId } | { kind: "search" } | null;

const isShown = (element: Element | null) => element !== null && element.getClientRects().length > 0;

/** The body of the Settings tile: the sections down the side and one of them at a time. */
export function SettingsPanel({ section, onSectionChange, ...body }: SettingsPanelProps) {
  const { data, view, actions } = body;
  const current = section ?? "general";
  const [query, setQuery] = useState("");
  const [target, setTarget] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const focusAfter = useRef<FocusAfter>(null);
  const headingId = useId();

  const accounts = data.accounts.status === "ready" ? data.accounts.data : [];
  const agents = data.agents.status === "ready" ? agentList(data.agents.data, accounts) : null;
  const providerKeys = data.keys.status === "ready" ? data.keys.data : [];
  const results = searchSettings(query, [
    ...SETTINGS_ENTRIES,
    ...(agents ? agentEntries(agents) : []),
    ...providerKeys.map((key): SettingsEntry => ({ section: "keys", target: `key:${key.provider}`, name: key.provider_name, words: "key" })),
  ]);
  const hasUpdate = data.updates.status === "ready" && data.updates.data.updates.length > 0;

  // A row asked for and never drawn is forgotten at the next move, so it cannot take focus later.
  const open = (next: SettingsSectionId, row: string | null = null) => {
    setTarget(row);
    focusAfter.current = { kind: "heading" };
    onSectionChange(next);
  };
  const pick = (entry: SettingsEntry) => {
    setQuery("");
    if (entry.isInMore && !view.isMoreAgentsOpen) actions.onToggleMoreAgents();
    open(entry.section, entry.target);
  };

  useLayoutEffect(() => {
    const wanted = focusAfter.current;
    const root = rootRef.current;
    if (!wanted || !root) return;
    focusAfter.current = null;
    if (wanted.kind === "search") root.querySelector("input")?.focus();
    else if (wanted.kind === "nav") root.querySelector<HTMLElement>(`[data-section="${wanted.section}"]`)?.focus();
    else if (!isShown(document.activeElement) || document.activeElement === document.body) headingRef.current?.focus();
  }, [section, query]);

  // The row a search led to may still be loading, so it is looked for after each draw.
  useEffect(() => {
    if (target === null) return;
    const row = rootRef.current?.querySelector<HTMLElement>(`[data-setting="${CSS.escape(target)}"]`);
    if (!row) return;
    row.scrollIntoView({ block: "center" });
    const control = row.querySelector<HTMLElement>("button:not(:disabled), input, [tabindex]");
    if (control) control.focus({ preventScroll: true });
    else {
      row.tabIndex = -1;
      row.focus({ preventScroll: true });
    }
    setTarget(null);
  });

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "/" || event.ctrlKey || event.metaKey || event.altKey || !(event.target instanceof HTMLElement)) return;
      const root = rootRef.current;
      if (!root || event.target.closest("input, textarea, [contenteditable='true']")) return;
      const owner = root.closest("[data-feature='settings']") ?? root;
      if (event.target !== document.body && !owner.contains(event.target)) return;
      event.preventDefault();
      const field = root.querySelector("input");
      if (isShown(field)) {
        field?.focus();
        return;
      }
      focusAfter.current = { kind: "search" };
      onSectionChange(null);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });

  return (
    <div ref={rootRef} className="h-full">
      <TwoPane
        isNavList
        isDetailOpen={section !== null}
        backTitle="Settings"
        onBack={() => {
          setTarget(null);
          focusAfter.current = { kind: "nav", section: current };
          onSectionChange(null);
        }}
        list={<SettingsNav current={current} query={query} results={results} markedSection={hasUpdate ? "about" : null} onQueryChange={setQuery} onSelect={open} onPick={pick} />}
        detail={
          <div role="group" aria-labelledby={headingId} data-feature={`settings-${current === "alerts" ? "notifications" : current}`} className="flex flex-1 flex-col gap-3 px-4 pt-2 pb-6">
            <h3 id={headingId} ref={headingRef} tabIndex={-1} className="text-md font-semibold">
              {settingsSection(current).label}
            </h3>
            <div key={current} className="flex flex-1 flex-col gap-2">
              <SettingsSectionBody section={current} {...body} />
            </div>
          </div>
        }
      />
    </div>
  );
}

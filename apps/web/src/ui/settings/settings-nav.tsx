import type { KeyboardEvent } from "react";
import { ListGroup } from "../list-group";
import { NavRow } from "../nav-row";
import { ResultRow } from "../result-row";
import { StateLine } from "../state-line";
import { TextField } from "../text-field";
import type { SettingsEntry } from "../settings-search";
import { SETTINGS_GROUPS, settingsSection, type SettingsSectionId } from "../settings-sections";

type SettingsNavProps = {
  current: SettingsSectionId;
  query: string;
  /** What the search found. Shown in place of the sections while a search is typed. */
  results: readonly SettingsEntry[];
  /** A section that holds an update. */
  markedSection: SettingsSectionId | null;
  onQueryChange: (query: string) => void;
  onSelect: (section: SettingsSectionId) => void;
  onPick: (entry: SettingsEntry) => void;
};

const ITEM_SELECTOR = "[data-nav-item]";

/** Arrows move between the search field and the rows under it. */
function moveFocus(event: KeyboardEvent<HTMLElement>): void {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const items = [...event.currentTarget.querySelectorAll<HTMLElement>(ITEM_SELECTOR)];
  const field = event.currentTarget.querySelector("input");
  const index = items.findIndex((item) => item.contains(document.activeElement));
  const isInField = document.activeElement === field;
  if (index < 0 && !isInField) return;
  event.preventDefault();
  const next = event.key === "ArrowDown" ? items[Math.min(index + 1, items.length - 1)] : index > 0 ? items[index - 1] : field;
  (next?.querySelector("button") ?? next)?.focus();
}

export function SettingsNav({ current, query, results, markedSection, onQueryChange, onSelect, onPick }: SettingsNavProps) {
  const isSearching = query.trim() !== "";
  return (
    <nav
      aria-label="Settings sections"
      onKeyDown={(event) => {
        if (event.key === "Escape" && isSearching) {
          event.preventDefault();
          onQueryChange("");
          event.currentTarget.querySelector("input")?.focus();
          return;
        }
        moveFocus(event);
      }}
      className="grid content-start gap-4 px-4 pt-2 pb-6"
    >
      <TextField icon="search" label="Search settings" placeholder="Search" value={query} onChange={onQueryChange} onEnter={results.length > 0 ? () => onPick(results[0]) : undefined} />
      {isSearching ? (
        <div role="group" aria-label="Search results" className="grid gap-1">
          {results.length === 0 && <StateLine kind="note" text="Nothing matches" />}
          {results.map((entry) => (
            <div key={`${entry.section}:${entry.target ?? ""}`} data-nav-item="" className="grid">
              <ResultRow icon={settingsSection(entry.section).icon} title={entry.name} detail={settingsSection(entry.section).label} onClick={() => onPick(entry)} />
            </div>
          ))}
        </div>
      ) : (
        SETTINGS_GROUPS.map((group) => (
          <ListGroup key={group.title} label={group.title}>
            {group.sections.map(({ id, icon, label }) => (
              <NavRow
                key={id}
                data-nav-item=""
                data-section={id}
                icon={icon}
                label={label}
                aria-current={id === current ? "page" : undefined}
                mark={id === markedSection ? "update waiting" : undefined}
                onClick={() => onSelect(id)}
              />
            ))}
          </ListGroup>
        ))
      )}
    </nav>
  );
}

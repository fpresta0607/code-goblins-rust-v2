import { useState } from "react";
import { IconButton } from "../icon-button";
import { joinClasses } from "../join-classes";
import { MenuButton, type MenuChoice } from "../menu-button";
import { TextField } from "../text-field";

const ALL_PROJECTS = "all-projects";

type Choices<Id extends string> = { label: string; choices: readonly MenuChoice<Id>[]; value: Id; onChoose: (id: Id) => void };

type ListControlsProps<View extends string, State extends string, Whose extends string> = {
  views: Choices<View>;
  projects: { choices: readonly MenuChoice<string>[]; value: string | null; onChoose: (projectId: string | null) => void };
  states: Choices<State>;
  whose: Choices<Whose>;
  query: string;
  onQuery: (query: string) => void;
};

function Chips<Id extends string>({ label, choices, value, onChoose }: Choices<Id>) {
  return (
    <span role="group" aria-label={label} className="flex flex-none items-center gap-1">
      {choices.map((choice) => (
        <button
          key={choice.id}
          type="button"
          aria-pressed={choice.id === value}
          onClick={() => onChoose(choice.id)}
          className={joinClasses("h-control-md flex-none rounded-control px-2 font-medium whitespace-nowrap transition-colors hover:bg-tint motion-reduce:transition-none", choice.id === value ? "bg-tint text-text" : "text-muted")}
        >
          {choice.label}
        </button>
      ))}
    </span>
  );
}

export function ListControls<View extends string, State extends string, Whose extends string>({ views, projects, states, whose, query, onQuery }: ListControlsProps<View, State, Whose>) {
  const [isSearching, setIsSearching] = useState(query !== "");
  const projectLabel = projects.choices.find((choice) => choice.id === projects.value)?.label ?? "Filters";
  return (
    <div className="grid gap-2">
      <div className="flex flex-wrap items-center gap-1">
        <IconButton
          icon="search"
          label="Search"
          aria-pressed={isSearching}
          onClick={() => {
            if (isSearching) onQuery("");
            setIsSearching(!isSearching);
          }}
        />
        <MenuButton label={views.label} choices={views.choices} value={views.value} onChoose={views.onChoose} isActive={views.value !== views.choices[0]?.id}>
          {views.choices.find((choice) => choice.id === views.value)?.label ?? views.label}
        </MenuButton>
        <MenuButton
          label="Filters"
          choices={[{ id: ALL_PROJECTS, label: "All projects" }, ...projects.choices]}
          value={projects.value ?? ALL_PROJECTS}
          onChoose={(id) => projects.onChoose(id === ALL_PROJECTS ? null : id)}
          isActive={projects.value !== null}
        >
          {projectLabel}
        </MenuButton>
        <Chips {...states} />
        <Chips {...whose} />
      </div>
      {isSearching && (
        <div
          onKeyDown={(event) => {
            if (event.key !== "Escape") return;
            event.stopPropagation();
            onQuery("");
            setIsSearching(false);
          }}
        >
          <TextField icon="search" label="Search" value={query} autoFocus onChange={onQuery} />
        </div>
      )}
    </div>
  );
}

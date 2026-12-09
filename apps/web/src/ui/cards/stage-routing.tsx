import { Goblin } from "../goblin";
import { RadarChart } from "../radar-chart";
import { NoteField } from "./note-field";
import { FactList, type CardFact } from "./fact-list";

export type StageRoutingProps = {
  persona: string;
  title: string;
  goblinName: string;
  radar: { label: string; axes: readonly string[]; need: readonly number[]; fit: readonly number[] };
  modelName: string;
  facts: readonly CardFact[];
  draft: string;
  onDraftChange: (draft: string) => void;
  onAddNote: () => void;
  onDictate: () => void;
};

export function StageRouting({ persona, title, goblinName, radar, modelName, facts, draft, onDraftChange, onAddNote, onDictate }: StageRoutingProps) {
  return (
    <aside aria-label={`${title} routing`} className="grid min-h-0 content-start gap-3 overflow-auto border-l border-divider px-3 pt-2 pb-4">
      <div className="flex items-center gap-2">
        <Goblin persona={persona} state="idle" size="sm" />
        <span className="font-semibold">{title}</span>
        <span className="text-xs text-muted">{goblinName}</span>
      </div>
      <RadarChart {...radar} />
      <ul className="grid gap-1 text-xs text-muted">
        <li className="flex items-center gap-2">
          <i className="w-4 border-t-2 border-dashed border-waiting" />
          what this stage needs
        </li>
        <li className="flex items-center gap-2">
          <i className="w-4 border-t-2 border-working" />
          {modelName}
        </li>
      </ul>
      <FactList facts={facts} />
      <NoteField draft={draft} onDraftChange={onDraftChange} onSubmit={onAddNote} onDictate={onDictate} />
    </aside>
  );
}

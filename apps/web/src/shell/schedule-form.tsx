import { useState } from "react";
import { Icon } from "../Icon";
import { MAX_TITLE_BYTES, type Schedule, type ScheduleEntry } from "../schedules-api";
import { CardFoot } from "../ui/cards/card-foot";
import { Pick } from "../ui/pick";
import { StateLine } from "../ui/state-line";
import { TextButton } from "../ui/text-button";
import { TextField } from "../ui/text-field";
import { draftOf, readDraft, repeatChoices, type ScheduleDraft } from "./schedules-model";

type ProjectChoice = { id: string; title: string };

type ScheduleFormProps = {
  saved: Schedule | null;
  projects: readonly ProjectChoice[];
  failure: string;
  isBusy: boolean;
  onSave: (entry: ScheduleEntry) => Promise<boolean>;
  onClose: () => void;
};

export function ScheduleForm({ saved, projects, failure, isBusy, onSave, onClose }: ScheduleFormProps) {
  const [draft, setDraft] = useState<ScheduleDraft>(() => draftOf(saved, projects.map((project) => project.id), Date.now()));
  const [problem, setProblem] = useState("");
  const [hasSent, setHasSent] = useState(false);
  const isProjectListed = projects.some((project) => project.id === draft.projectId);
  const projectChoices = isProjectListed || draft.projectId === "" ? projects : [...projects, { id: draft.projectId, title: draft.projectId }];
  const change = (part: Partial<ScheduleDraft>) => setDraft((current) => ({ ...current, ...part }));

  const save = () => {
    const reading = readDraft(draft, saved, Date.now());
    if (reading.kind === "refused") return setProblem(reading.problem);
    setProblem("");
    setHasSent(true);
    void onSave(reading.entry).then((isSaved) => {
      if (isSaved) onClose();
    });
  };
  const shownProblem = problem || (hasSent ? failure : "");

  return (
    <form
      aria-label={saved ? `Edit ${saved.title}` : "New schedule"}
      data-feature="schedule-form"
      onSubmit={(event) => {
        event.preventDefault();
        save();
      }}
      className="grid gap-2 pb-2"
    >
      <div role="group" aria-label="Project" className="flex flex-wrap items-center gap-1">
        <span className="pr-1 text-xs text-muted">Project</span>
        {projectChoices.map((project) => (
          <Pick key={project.id} lead={<Icon name="repo" />} label="Project" value={project.title} isActive={project.id === draft.projectId} onClick={() => change({ projectId: project.id })} />
        ))}
      </div>
      <TextField icon="edit" label="Title" maxLength={MAX_TITLE_BYTES} value={draft.title} onChange={(title) => change({ title })} onEnter={save} />
      <TextField icon="comment" label="Ask" value={draft.ask} onChange={(ask) => change({ ask })} onEnter={save} />
      <div className="field-frame flex h-control-lg items-center gap-2 rounded-control bg-sunk px-3 text-muted">
        <Icon name="clock" className="flex-none" />
        <input
          type="datetime-local"
          aria-label="When"
          value={draft.when}
          onChange={(event) => change({ when: event.target.value })}
          onKeyDown={(event) => {
            if (event.key !== "Enter") return;
            event.preventDefault();
            save();
          }}
          className="min-w-0 flex-1 text-text"
        />
      </div>
      <div role="group" aria-label="Repeats" className="flex flex-wrap items-center gap-1">
        <span className="pr-1 text-xs text-muted">Repeats</span>
        {repeatChoices(saved?.timing ?? null).map((choice) => (
          <Pick key={choice.id} lead={<Icon name="refresh" />} label="Repeats" value={choice.name} isActive={choice.id === draft.repeatId} onClick={() => change({ repeatId: choice.id })} />
        ))}
      </div>
      {shownProblem && <StateLine kind="error" text={shownProblem} />}
      <CardFoot>
        <TextButton onClick={onClose}>Cancel</TextButton>
        <span className="flex-1" />
        <TextButton disabled={isBusy} onClick={save}>
          Save
        </TextButton>
      </CardFoot>
    </form>
  );
}

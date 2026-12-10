import { Icon } from "../Icon";
import type { Schedule, ScheduleEntry } from "../schedules-api";
import { AccountLine } from "../ui/cards/account-line";
import { FactList } from "../ui/cards/fact-list";
import { IconButton } from "../ui/icon-button";
import { ListGroup } from "../ui/list-group";
import { RemoveButton } from "../ui/remove-button";
import { StateLine } from "../ui/state-line";
import { ScheduleForm } from "./schedule-form";
import type { ScheduleRow } from "./schedules-model";

type ScheduleListProps = {
  rows: readonly ScheduleRow[];
  projects: readonly { id: string; title: string }[];
  editing: Schedule | null;
  failure: { scheduleId: string; message: string } | null;
  saveFailure: string;
  isBusy: boolean;
  onChange: (scheduleId: string, action: "pause" | "resume" | "remove") => void;
  onEdit: (scheduleId: string) => void;
  onSave: (entry: ScheduleEntry) => Promise<boolean>;
  onClose: () => void;
};

export function ScheduleList({ rows, projects, editing, failure, saveFailure, isBusy, onChange, onEdit, onSave, onClose }: ScheduleListProps) {
  return (
    <ListGroup label="Saved">
      {rows.length === 0 && <StateLine kind="note" text="No schedules yet" />}
      {rows.map((row) => (
        <div key={row.id} role="group" aria-label={row.title} className="grid gap-1 pb-2">
          <AccountLine lead={<Icon name="clock" className="mx-1 size-icon-lg text-muted" />} name={row.title} detail={row.detail}>
            {editing?.id !== row.id && (
              <>
                <IconButton
                  icon={row.isPaused ? "play" : "pause"}
                  label={`${row.isPaused ? "Resume" : "Pause"} ${row.title}`}
                  disabled={isBusy}
                  onClick={() => onChange(row.id, row.isPaused ? "resume" : "pause")}
                />
                <IconButton icon="edit" label={`Edit ${row.title}`} onClick={() => onEdit(row.id)} />
                <RemoveButton label={`Remove ${row.title}`} onRemove={() => onChange(row.id, "remove")} />
              </>
            )}
          </AccountLine>
          <div className="flex gap-3">
            <span className="mx-1 w-icon-lg flex-none" />
            <FactList facts={row.facts} />
          </div>
          {failure?.scheduleId === row.id && <StateLine kind="error" text={failure.message} />}
          {editing?.id === row.id && <ScheduleForm saved={editing} projects={projects} failure={saveFailure} isBusy={isBusy} onSave={onSave} onClose={onClose} />}
        </div>
      ))}
    </ListGroup>
  );
}

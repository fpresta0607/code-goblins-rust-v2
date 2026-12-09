import { useState } from "react";
import { Icon } from "../Icon";
import type { Schedule } from "../schedules-api";
import { Keycap } from "../ui/keycap";
import { ListGroup } from "../ui/list-group";
import { Loaded } from "../ui/loaded";
import { PanelBody } from "../ui/panel-body";
import { StateLine } from "../ui/state-line";
import { projectChoices } from "./project-choices";
import { ScheduleForm } from "./schedule-form";
import { ScheduleList } from "./schedule-list";
import { scheduleRows } from "./schedules-model";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";
import { useSchedules } from "./use-schedules";

type OpenForm = { kind: "new" } | { kind: "edit"; saved: Schedule };

export function SchedulesTile({ tileId }: { tileId: string }) {
  const { token, projects, crewSources } = useShell();
  const schedules = useSchedules(token);
  const [form, setForm] = useState<OpenForm | null>(null);
  const ownProjects = projectChoices(projects, crewSources.tasks).projects;
  const projectName = (projectId: string) => projects.find((project) => project.id === projectId)?.name ?? projectId;
  const close = () => setForm(null);
  return (
    <TileFrame tileId={tileId} data-feature="schedules" lead={<Icon name="clock" />} name="Schedules">
      <PanelBody>
        {schedules.staleError && <StateLine kind="error" text={schedules.staleError} onRetry={schedules.refresh} />}
        <Loaded state={schedules.state} unavailable="Schedules are not reported yet" onRetry={schedules.refresh}>
          {(saved) => (
            <>
              {schedules.notice && <StateLine kind="note" text={schedules.notice} />}
              <ScheduleList
                rows={scheduleRows(saved, projectName)}
                projects={ownProjects}
                editing={form?.kind === "edit" ? form.saved : null}
                failure={schedules.changeFailure}
                saveFailure={schedules.saveFailure}
                isBusy={schedules.isBusy}
                onChange={(scheduleId, action) => {
                  const schedule = saved.find((candidate) => candidate.id === scheduleId);
                  if (schedule) schedules.change(schedule, action);
                }}
                onEdit={(scheduleId) => {
                  const schedule = saved.find((candidate) => candidate.id === scheduleId);
                  if (schedule) setForm({ kind: "edit", saved: schedule });
                }}
                onSave={(entry) => (form?.kind === "edit" ? schedules.edit(form.saved, entry) : Promise.resolve(false))}
                onClose={close}
              />
              {form?.kind === "new" ? (
                <ListGroup label="New schedule">
                  <ScheduleForm saved={null} projects={ownProjects} failure={schedules.saveFailure} isBusy={schedules.isBusy} onSave={schedules.create} onClose={close} />
                </ListGroup>
              ) : (
                <div>
                  <Keycap icon="plus" onClick={() => setForm({ kind: "new" })}>
                    New schedule
                  </Keycap>
                </div>
              )}
            </>
          )}
        </Loaded>
      </PanelBody>
    </TileFrame>
  );
}

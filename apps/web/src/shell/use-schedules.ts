import { useMemo, useState } from "react";
import { createSchedulesClient, type Schedule, type ScheduleEntry } from "../schedules-api";
import { useOperationPress } from "../use-operation-press";
import { scheduleIdFor } from "./schedules-model";
import { useServedPoll } from "./use-served-poll";
import { POLL_INTERVAL_MS } from "./use-shell-data";

type ScheduleScope = "save" | "change";
type ScheduleChange = "pause" | "resume" | "remove";

export function useSchedules(token: string) {
  const client = useMemo(() => createSchedulesClient(token), [token]);
  const served = useServedPoll(client.schedules, POLL_INTERVAL_MS);
  const operation = useOperationPress<ScheduleScope>();
  const [changedId, setChangedId] = useState<string | null>(null);
  const [notice, setNotice] = useState("");
  const { refresh } = served;
  const failureOf = (scope: ScheduleScope) => (operation.failure?.scope === scope ? operation.failure.message : "");
  const sent = async (send: () => Promise<unknown>) => {
    setNotice("");
    try {
      await send();
    } finally {
      refresh();
    }
  };

  const create = (entry: ScheduleEntry) =>
    operation.press({ key: `create:${JSON.stringify(entry)}`, scope: "save" }, (saveId) => sent(() => client.create(scheduleIdFor(entry.title, saveId), entry)));
  const edit = (saved: Schedule, entry: ScheduleEntry) =>
    operation.press({ key: `edit:${saved.id}:${saved.revision}:${JSON.stringify(entry)}`, scope: "save" }, () => sent(() => client.edit(saved.id, saved.revision, entry)));
  const change = (schedule: Schedule, action: ScheduleChange) => {
    setChangedId(schedule.id);
    void operation.press({ key: `${action}:${schedule.id}`, scope: "change" }, () =>
      sent(async () => {
        if (action !== "remove") return client[action](schedule.id);
        const deleted = await client.remove(schedule.id);
        if (deleted.is_run_in_progress) setNotice(`${schedule.title} was removed while the CEO had its ask`);
      }),
    );
  };

  return {
    state: served.state,
    staleError: served.staleError,
    refresh,
    isBusy: operation.busy !== null,
    notice,
    saveFailure: failureOf("save"),
    changeFailure: changedId !== null && failureOf("change") ? { scheduleId: changedId, message: failureOf("change") } : null,
    create,
    edit,
    change,
  };
}

import { useMemo, useState } from "react";
import { createSettingsClient } from "../settings-api";
import type { DecisionChanges } from "../ui/cards/away-report";
import { useLoadable } from "../ui/use-loadable";
import { useOperationPress } from "../use-operation-press";
import { usePolled } from "../use-polled";
import { awayMode, awayNotice, isSilencing, persistSeenReport, readSeenReport, shownReportId, switchPress, type AwayPress } from "./away-model";
import { PREFERENCES } from "./preferences";
import { POLL_INTERVAL_MS } from "./use-shell-data";

export function useAway(token: string) {
  const client = useMemo(() => createSettingsClient(token), [token]);
  const status = usePolled(client.away, POLL_INTERVAL_MS);
  const operation = useOperationPress<"switch" | "change">();
  const [seenId, setSeenId] = useState(() => readSeenReport(PREFERENCES));
  const [changed, setChanged] = useState<ReadonlyMap<number, string>>(() => new Map());
  const [changingSeq, setChangingSeq] = useState<number | null>(null);
  const [reopenedId, setReopenedId] = useState<string | null>(null);
  const mode = awayMode(status.value, status.error);
  const latestReportId = status.value?.last_report ?? null;
  const reportId = reopenedId ?? shownReportId(status.value, seenId);
  const report = useLoadable(reportId === null ? null : (signal) => client.awayReport(reportId, signal), reportId ?? "");
  const { refresh } = status;
  const isBusy = operation.busy !== null;
  const press = switchPress(mode);

  const flip = (target: AwayPress) => {
    void operation.press({ key: `switch:${target}`, scope: "switch" }, async () => {
      try {
        await (target === "on" ? client.turnAwayOn() : client.turnAwayOff());
      } finally {
        refresh();
      }
    });
  };

  const changes: DecisionChanges = {
    changed,
    isBusy,
    failure: operation.failure?.scope === "change" && changingSeq !== null ? { seq: changingSeq, message: operation.failure.message } : null,
    onChange: (seq, text) => {
      setChangingSeq(seq);
      void operation.press({ key: `change:${seq}`, scope: "change" }, async () => {
        const change = await client.changeAwayDecision(seq, text);
        setChanged((current) => new Map(current).set(change.decision_seq, change.text));
      });
    },
  };

  return {
    mode,
    isSilencing: isSilencing(mode),
    notice: awayNotice(mode),
    problem: mode === "unreadable" ? "" : (operation.failure?.scope === "switch" ? operation.failure.message : "") || (reportId !== null && report.state.status === "error" ? report.state.message : "") || status.error,
    switchMode: press === null ? undefined : () => flip(press),
    turnOn: () => flip("on"),
    report: reportId === null ? null : report.state,
    changes,
    hasLatestReport: latestReportId !== null,
    openLatestReport: () => setReopenedId(latestReportId),
    closeReport: () => {
      if (reportId === null) return;
      persistSeenReport(reportId, PREFERENCES);
      setSeenId(reportId);
      setReopenedId(null);
    },
  };
}

export type Away = ReturnType<typeof useAway>;

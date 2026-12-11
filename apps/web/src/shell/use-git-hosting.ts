import { useMemo } from "react";
import { createGitHostingClient, type GitHostingClient, type Listed } from "../git-hosting-api";
import { useOperationPress } from "../use-operation-press";
import { useShell } from "./shell-context";
import { useServedPoll } from "./use-served-poll";

const LIST_POLL_MS = 60_000;

export function useGitHosting<Row>(read: (client: GitHostingClient, signal: AbortSignal) => Promise<Listed<Row>>) {
  const { token } = useShell();
  const client = useMemo(() => createGitHostingClient(token), [token]);
  const listed = useServedPoll((signal) => read(client, signal), LIST_POLL_MS);
  const refreshing = useOperationPress<"refresh">();
  const refresh = () => {
    void refreshing.press({ key: "refresh", scope: "refresh" }, async () => {
      await client.refresh();
      listed.refresh();
    });
  };
  return { client, state: listed.state, staleError: listed.staleError, retry: listed.refresh, refresh, isRefreshing: refreshing.busy !== null, refreshFailure: refreshing.failure?.message };
}

import { useMemo } from "react";
import { Icon } from "../Icon";
import { createTerminalClient } from "../terminal-api";
import { usePolled } from "../use-polled";
import { useShell } from "./shell-context";
import { TerminalChooser } from "./terminal-chooser";
import { folderName } from "./terminal-model";
import { TerminalView } from "./terminal-view";
import { TileFrame } from "./tile-frame";
import { POLL_INTERVAL_MS } from "./use-shell-data";

export function TerminalTile({ tileId, sessionId }: { tileId: string; sessionId: string | null }) {
  const { token, projects } = useShell();
  const client = useMemo(() => createTerminalClient(token), [token]);
  const sessions = usePolled(client.sessions, POLL_INTERVAL_MS);
  const session = sessions.value?.find((candidate) => candidate.id === sessionId);
  return (
    <TileFrame tileId={tileId} data-feature="terminal" lead={<Icon name="terminal" />} name="Terminal" detail={session && folderName(session.cwd, projects)}>
      {sessionId === null ? <TerminalChooser tileId={tileId} client={client} sessions={sessions} /> : <TerminalView client={client} sessionId={sessionId} sessions={sessions} />}
    </TileFrame>
  );
}

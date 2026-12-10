import { useState } from "react";
import { createOperationIntents } from "../operation-intents";
import type { TerminalClient, TerminalSession } from "../terminal-api";
import { ready, type Loadable } from "../ui/loadable";
import { TerminalPicker } from "../ui/terminal/terminal-picker";
import type { TerminalRowView } from "../ui/terminal/terminal-types";
import { errorMessage, type Polled } from "../use-polled";
import { useShell } from "./shell-context";
import { ownerTerminalId, ownerTerminals, SHELL_ARGV } from "./terminal-model";

type TerminalChooserProps = {
  tileId: string;
  client: TerminalClient;
  sessions: Polled<readonly TerminalSession[]>;
};

export function TerminalChooser({ tileId, client, sessions }: TerminalChooserProps) {
  const { projects, tiles, addProject } = useShell();
  const [intents] = useState(() => createOperationIntents(() => ownerTerminalId(crypto.randomUUID())));
  const [isStarting, setIsStarting] = useState(false);
  const [failure, setFailure] = useState("");
  const terminals: Loadable<readonly TerminalRowView[]> = sessions.value
    ? ready(ownerTerminals(sessions.value, projects))
    : sessions.error
      ? { status: "error", message: sessions.error }
      : { status: "loading" };

  const start = (projectId: string) => {
    const project = projects.find((candidate) => candidate.id === projectId);
    if (!project) return;
    const scope = `terminal:${project.id}`;
    const id = intents.operation(scope, project.cwd);
    setIsStarting(true);
    setFailure("");
    client.start({ id, cwd: project.cwd, argv: SHELL_ARGV }).then(
      (session) => {
        intents.complete(scope);
        tiles.choose(tileId, { kind: "terminal", sessionId: session.id });
      },
      (error: unknown) => {
        setIsStarting(false);
        setFailure(errorMessage(error));
      },
    );
  };

  return (
    <TerminalPicker
      terminals={terminals}
      folders={projects.map((project) => ({ id: project.id, title: project.name, detail: project.cwd }))}
      isStarting={isStarting}
      failure={failure || (sessions.value ? sessions.error : "")}
      onAttach={(id) => tiles.choose(tileId, { kind: "terminal", sessionId: id })}
      onStart={start}
      onRetry={sessions.refresh}
      onAddProject={addProject}
      onBack={tiles.backFrom(tileId)}
    />
  );
}

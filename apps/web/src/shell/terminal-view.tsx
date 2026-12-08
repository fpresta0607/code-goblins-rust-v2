import { lazy, Suspense, useState } from "react";
import type { TerminalClient, TerminalSession } from "../terminal-api";
import { TextButton } from "../ui/text-button";
import type { Polled } from "../use-polled";
import { StatusLine } from "./status-line";
import { sessionPhase, terminalLine, type Attachment } from "./terminal-model";

const TerminalScreen = lazy(() => import("./terminal-screen").then((module) => ({ default: module.TerminalScreen })));

type TerminalViewProps = {
  client: TerminalClient;
  sessionId: string;
  sessions: Polled<readonly TerminalSession[]>;
};

export function TerminalView({ client, sessionId, sessions }: TerminalViewProps) {
  const session = sessions.value ? (sessions.value.find((candidate) => candidate.id === sessionId) ?? null) : undefined;
  const isOpen = session ? sessionPhase(session) === "open" : false;
  const [hasOpened, setHasOpened] = useState(false);
  if (isOpen && !hasOpened) setHasOpened(true);
  const [attempt, setAttempt] = useState(0);
  const [attachment, setAttachment] = useState<Attachment>({ status: "opening" });
  const [isInputRefused, setIsInputRefused] = useState(false);
  const isObserving = (session?.unresolved_operations.length ?? 0) > 0;
  const line = terminalLine(session, attachment, sessions.error === "");

  const reconnect = () => {
    setAttachment({ status: "opening" });
    setAttempt((current) => current + 1);
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      {line && (
        <div className="flex flex-none items-center gap-2 px-4 py-2">
          <StatusLine text={line.text} tone={line.tone} className="min-w-0 flex-1 wrap-anywhere" />
          {line.canReconnect && <TextButton onClick={reconnect}>Reconnect</TextButton>}
        </div>
      )}
      {isInputRefused && <StatusLine text="Paste too large" tone="danger" className="flex-none px-4 py-2" />}
      {hasOpened && (
        <Suspense fallback={null}>
          <TerminalScreen client={client} sessionId={sessionId} attempt={attempt} isObserving={isObserving} onAttachment={setAttachment} onInputRefused={setIsInputRefused} />
        </Suspense>
      )}
    </div>
  );
}

import type { CardFact } from "../cards/fact-list";

export type ConnectionState = "on" | "off" | "waiting" | "done" | "working" | "denied" | "unknown";
export type ConnectorState = Extract<ConnectionState, "on" | "off" | "waiting">;
export type CallState = Extract<ConnectionState, "done" | "waiting" | "working" | "denied" | "unknown">;

export type CallView = { id: string; tool: string; detail: string; state: CallState };

export type ConnectorView = {
  id: string;
  name: string;
  toolCount: number;
  waitingCount: number;
  state: ConnectorState;
  facts: readonly CardFact[];
  tools: readonly string[];
  calls: readonly CallView[];
};

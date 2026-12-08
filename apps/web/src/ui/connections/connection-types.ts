import type { CardFact } from "../cards/fact-list";

export type ConnectionState = "on" | "off" | "waiting" | "ran" | "denied" | "running" | "unknown";
export type ConnectorState = Extract<ConnectionState, "on" | "off" | "waiting">;
export type CallState = Extract<ConnectionState, "ran" | "denied" | "waiting" | "running" | "unknown">;

export type CallView = { id: string; tool: string; detail: string; state: CallState };

export type ConnectorView = {
  id: string;
  name: string;
  toolCount: number;
  state: ConnectorState;
  facts: readonly CardFact[];
  tools: readonly string[];
  calls: readonly CallView[];
};

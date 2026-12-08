import type { EnvironmentVariable, ScopedVariable } from "../settings-api";
import { formatDay, joinWords } from "./figure-format.ts";

/** The engine refuses a plain value under any of these, so the screen never offers one. */
const SENSITIVE_WORDS = ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL", "AUTHORIZATION", "COOKIE", "BEARER"] as const;
const URL_WITH_CREDENTIALS = /^[a-z][a-z0-9+.-]*:\/\/[^/?#\s]+@/i;
const VARIABLE_NAME = /^[A-Za-z_][A-Za-z0-9_]{0,127}$/;
const RESERVED_PREFIXES = ["GOBLINS_", "HC_", "HERDR_"] as const;

export function isSensitiveName(name: string): boolean {
  const upper = name.toUpperCase();
  return SENSITIVE_WORDS.some((word) => upper.includes(word));
}

/** True for an address that carries a user or password before its host. */
export function hasUrlCredentials(value: string): boolean {
  return URL_WITH_CREDENTIALS.test(value.trim());
}

/** A variable that must be saved as a secret: a sensitive name, or an address with credentials in it. */
export function mustBeSecret(name: string, value: string): boolean {
  return isSensitiveName(name) || (name.toUpperCase().endsWith("_URL") && hasUrlCredentials(value));
}

/** Why a name cannot be used, or null when it can. */
export function variableNameProblem(name: string): string | null {
  if (!VARIABLE_NAME.test(name)) return "Use letters, digits and underscores";
  if (RESERVED_PREFIXES.some((prefix) => name.toUpperCase().startsWith(prefix))) return "Reserved for Goblins";
  return null;
}

/** A project's variables over the ones for all projects: its own win by name, and the rest are marked as inherited. */
export function mergeEnvironment(shared: readonly EnvironmentVariable[], project: readonly EnvironmentVariable[]): ScopedVariable[] {
  const ownNames = new Set(project.map((variable) => variable.name));
  const own = project.map((variable): ScopedVariable => ({ ...variable, inherited_from: null }));
  const inherited = shared.filter((variable) => !ownNames.has(variable.name)).map((variable): ScopedVariable => ({ ...variable, inherited_from: "all_projects" }));
  return [...own, ...inherited].sort((left, right) => left.name.localeCompare(right.name));
}

/** Which agents receive a variable. An agent the screen does not know is named by its identifier. */
export function recipientsText(agentIds: readonly string[], agentNames: Readonly<Record<string, string>>): string {
  if (agentIds.length === 0) return "every agent";
  return `${joinWords(agentIds.map((agentId) => agentNames[agentId] ?? agentId))} only`;
}

/** The one secondary line of a variable row: where it comes from, when a secret last changed, who receives it. */
export function variableDetail(variable: ScopedVariable, agentNames: Readonly<Record<string, string>>, timeZone?: string): string {
  const parts: string[] = [];
  if (variable.inherited_from) parts.push("from all projects");
  if (variable.is_secret) parts.push(`changed ${formatDay(variable.updated_at_ms, timeZone)}`);
  parts.push(recipientsText(variable.agent_ids, agentNames));
  return parts.join(", ");
}

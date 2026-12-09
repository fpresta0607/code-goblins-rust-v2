import type { GoblinContext } from "../settings-api";
import { clampRatio, formatShare, formatTokens } from "./figure-format.ts";

export type ContextSegment = { label: string; tokens: number; ratio: number; isFree: boolean };

const PARTS = [
  { kind: "messages", label: "Messages" },
  { kind: "tools", label: "Tools" },
  { kind: "system", label: "System" },
  { kind: "skills", label: "Skills" },
  { kind: "memory", label: "Memory" },
] as const;

export function contextRatio(context: GoblinContext): number {
  return clampRatio(context.used_tokens / context.window_tokens);
}

/** What fills the context, in a fixed order, then what the parts leave unexplained, then what is free. */
export function contextSegments(context: GoblinContext): ContextSegment[] {
  const segment = (label: string, tokens: number, isFree = false) => ({ label, tokens, ratio: clampRatio(tokens / context.window_tokens), isFree });
  const reported = PARTS.flatMap((part) => {
    const tokens = context.parts.filter((entry) => entry.kind === part.kind).reduce((sum, entry) => sum + entry.tokens, 0);
    return tokens > 0 ? [segment(part.label, tokens)] : [];
  });
  const explained = reported.reduce((sum, entry) => sum + entry.tokens, 0);
  const other = context.used_tokens - explained;
  const free = Math.max(context.window_tokens - context.used_tokens, 0);
  return [...reported, ...(other > 0 ? [segment("Other", other)] : []), segment("Free", free, true)];
}

/** True once the context has reached the share at which the agent compacts. */
export function isNearCompaction(context: GoblinContext): boolean {
  return context.compacts_at_ratio !== undefined && contextRatio(context) >= context.compacts_at_ratio;
}

/** Lit blocks of a block meter. Any use at all lights one. */
export function gaugeBlocks(ratio: number, blockCount: number): number {
  const lit = Math.round(clampRatio(ratio) * blockCount);
  return ratio > 0 ? Math.max(lit, 1) : 0;
}

export function contextFigures(context: GoblinContext): { share: string; fill: string; compactsAt: string | null } {
  return {
    share: formatShare(contextRatio(context)),
    fill: `${formatTokens(context.used_tokens)} of ${formatTokens(context.window_tokens)}`,
    compactsAt: context.compacts_at_ratio === undefined ? null : formatShare(context.compacts_at_ratio),
  };
}

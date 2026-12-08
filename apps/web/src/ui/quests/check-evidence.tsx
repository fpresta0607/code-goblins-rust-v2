import { ShellBlock } from "../stream/shell-block";
import type { CheckEvidenceView } from "./quest-types";

export function CheckEvidence({ evidence }: { evidence: CheckEvidenceView }) {
  const hasShell = evidence.command !== null || evidence.output.length > 0;
  return (
    <div data-feature="quest-check-evidence" className="grid gap-2 pb-2 pl-6">
      {hasShell && <ShellBlock command={evidence.command ?? undefined} lines={evidence.output.map((text) => ({ text }))} />}
      {evidence.findings.length > 0 && (
        <ul className="grid gap-1">
          {evidence.findings.map((finding) => (
            <li key={finding}>{finding}</li>
          ))}
        </ul>
      )}
      <div className="grid gap-1 font-mono text-xs">
        {evidence.facts.map((fact) => (
          <span key={fact.label} className="flex gap-2">
            <span className="flex-none text-muted">{fact.label}</span>
            <span className="min-w-0 wrap-anywhere">{fact.value}</span>
          </span>
        ))}
      </div>
    </div>
  );
}

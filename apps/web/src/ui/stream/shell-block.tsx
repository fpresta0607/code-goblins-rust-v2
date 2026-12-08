import { FoldLine } from "./fold-line";

export type ShellLine = { text: string; result?: string; isFailure?: boolean };

type ShellBlockProps = {
  /** Absent for output that no command line produced. */
  command?: string;
  lines: readonly ShellLine[];
  hiddenLineCount?: number;
  onShowRest?: () => void;
};

export function ShellBlock({ command, lines, hiddenLineCount = 0, onShowRest }: ShellBlockProps) {
  return (
    <div className="grid gap-1">
      <div className="rounded-control bg-sunk px-3 py-2 font-mono text-xs leading-relaxed wrap-anywhere whitespace-pre-wrap">
        {command !== undefined && (
          <div>
            <span className="text-muted">$</span> {command}
          </div>
        )}
        {lines.map((line, index) => (
          <div key={`${index}-${line.text}`}>
            {line.text}
            {line.result && <span className={line.isFailure ? "text-danger" : "text-working"}> {line.result}</span>}
          </div>
        ))}
      </div>
      {hiddenLineCount > 0 && onShowRest && <FoldLine label={`${hiddenLineCount} more lines`} onClick={onShowRest} />}
    </div>
  );
}

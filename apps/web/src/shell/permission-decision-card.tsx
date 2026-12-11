import { permissionChoices, type Decision } from "../decision-queue";
import { diffRows } from "../line-diff";
import { toWords } from "../stream-items";
import type { CardFact } from "../ui/cards/fact-list";
import { PermissionCard } from "../ui/cards/permission-card";
import { DiffBlock } from "../ui/stream/diff-block";
import { summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";

type PermissionDecisionCardProps = {
  decision: Extract<Decision, { kind: "permission" }>;
  pager: DecisionPager;
};

/** A goblin asks before it runs a command or changes a file, and shows exactly
 * what and in which folder. Allow in this chat also answers the same kind of
 * request for the rest of the chat; a request not shown whole can only be declined. */
export function PermissionDecisionCard({ decision, pager }: PermissionDecisionCardProps) {
  const { decisions, crewSources } = useShell();
  const { permission } = decision;
  const { allowIndex, rejectIndex } = permissionChoices(permission);
  const summary = summarizeDecision(decision, crewSources);
  const isFileChange = permission.changes.length > 0 || permission.paths.length > 0;
  const command = permission.command ?? (isFileChange ? null : permission.title);
  const changed = new Set(permission.changes.map((change) => change.path));
  const facts: CardFact[] = [
    { icon: "wrench", text: toWords(permission.tool_kind) },
    { icon: "folder", text: <span className="wrap-anywhere">{permission.folder}</span> },
    ...permission.paths.filter((path) => !changed.has(path)).map((path): CardFact => ({ icon: "file", text: <span className="wrap-anywhere">{path}</span> })),
  ];
  if (permission.is_outside_sandbox) facts.push({ icon: "warning", tone: "waiting", text: "Outside the sandbox" });
  if (permission.paths_unknown) facts.push({ icon: "warning", tone: "waiting", text: "Some files unnamed" });
  if (permission.changes.some((change) => change.is_cut)) facts.push({ icon: "warning", tone: "waiting", text: "Change cut short" });
  if (permission.has_hidden_characters) facts.push({ icon: "warning", tone: "danger", text: "Hidden characters shown" });
  if (!permission.is_whole) facts.push({ icon: "warning", tone: "danger", text: "Not shown whole" });
  const canAllow = allowIndex !== null && permission.is_whole;
  const decide = (index: number | null, scope: "once" | "chat" = "once") => void decisions.decidePermission(decision.id, permission, index, scope);
  return (
    <PermissionCard
      data-feature="permission-card"
      persona={summary.persona}
      asker={summary.title}
      command={command}
      changes={permission.changes.map((change, index) => (
        <DiffBlock key={index} path={change.path} rows={diffRows(change.old_text, change.new_text ?? "")} />
      ))}
      facts={facts}
      pager={pager.total > 1 ? pager : undefined}
      isBusy={decisions.busyId !== null}
      onCopy={command === null ? undefined : () => void navigator.clipboard.writeText(command)}
      onDecline={() => decide(rejectIndex)}
      onAllowInChat={canAllow && permission.can_allow_in_chat ? () => decide(allowIndex, "chat") : undefined}
      onAllowOnce={canAllow ? () => decide(allowIndex) : undefined}
    />
  );
}

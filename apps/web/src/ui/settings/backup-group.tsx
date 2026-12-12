import { useState } from "react";
import { Icon, type IconName } from "../../Icon";
import type { BackupTaken, UninstallPlan } from "../../settings-api";
import { backupPathProblem, backupResult, restoreCommand, uninstallCommand } from "../backup-rules";
import { AccountLine } from "../cards/account-line";
import { CheckBox } from "../check-box";
import { IconButton } from "../icon-button";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { SettingRow } from "../setting-row";
import { settingRow } from "../settings-sections";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { TextField } from "../text-field";

export type BackupGroupProps = {
  plan: Loadable<UninstallPlan>;
  backup: Loadable<BackupTaken | null>;
  isRemovingData: boolean;
  failure?: string;
  isBusy: boolean;
  uninstallReceipt?: string;
  onBackUp: (path: string) => void;
  onUninstall: (path: string, confirmation: string) => void;
  onRemoveDataChange: (isRemoving: boolean) => void;
  onRetryPlan: () => void;
};

export function BackupGroup({ plan, backup, isRemovingData, failure, isBusy, uninstallReceipt, onBackUp, onUninstall, onRemoveDataChange, onRetryPlan }: BackupGroupProps) {
  const [path, setPath] = useState("");
  const taken = backup.status === "ready" ? backup.data : null;
  const stateDir = plan.status === "ready" ? plan.data.state_dir : (taken?.state_dir ?? null);
  const problem = backupPathProblem(path, [stateDir]);
  const canBackUp = !isBusy && backup.status !== "loading" && problem === null;
  const backUp = canBackUp ? () => onBackUp(path.trim()) : undefined;
  return (
    <ListGroup label="Backup">
      <SettingRow {...settingRow("back-up")}>
        <TextButton disabled={!canBackUp} onClick={backUp}>
          Back up
        </TextButton>
      </SettingRow>
      <TextField icon="folder" label="Backup folder" placeholder="Full path of a new folder" value={path} onChange={setPath} onEnter={backUp} />
      {path.trim() !== "" && problem !== null && <StateLine kind="note" text={problem} />}
      {backup.status === "loading" && <StateLine kind="loading" text="Backing up" />}
      {taken && <StateLine kind="note" text={`Backed up ${backupResult(taken)}`} />}
      {failure && <StateLine kind="error" text={failure} />}
      {stateDir !== null && <CommandRow row="restore" command={restoreCommand(stateDir, taken?.backup ?? "")} />}
      <Loaded state={plan} unavailable="The uninstall plan is not reported yet" onRetry={onRetryPlan}>
        {(shown) =>
          uninstallReceipt ? (
            <StateLine kind="note" text={`Check ${uninstallReceipt} for the result before removing the package.`} />
          ) : (
            <UninstallSteps key={shown.confirmation} plan={shown} taken={taken} isRemovingData={isRemovingData} isBusy={isBusy} onUninstall={onUninstall} onRemoveDataChange={onRemoveDataChange} />
          )
        }
      </Loaded>
    </ListGroup>
  );
}

type UninstallStepsProps = {
  plan: UninstallPlan;
  isBusy: boolean;
  taken: BackupTaken | null;
  isRemovingData: boolean;
  onUninstall: (path: string, confirmation: string) => void;
  onRemoveDataChange: (isRemoving: boolean) => void;
};

function UninstallSteps({ plan, taken, isRemovingData, isBusy, onUninstall, onRemoveDataChange }: UninstallStepsProps) {
  const [isConfirming, setIsConfirming] = useState(false);
  const [path, setPath] = useState("");
  const problem = backupPathProblem(path, [plan.state_dir, plan.install_dir], taken ? [taken.backup] : []);
  const canUninstall = problem === null && !isBusy && plan.remove_data === isRemovingData;
  return (
    <>
      <CommandRow row="uninstall" command={uninstallCommand(plan, problem === null ? path : "")} />
      <div className="flex items-center gap-2">
        <CheckBox label="Remove data" isChecked={isRemovingData} onToggle={() => onRemoveDataChange(!isRemovingData)} />
        <span aria-hidden="true">Remove data</span>
      </div>
      <TextField
        icon="folder"
        label="Uninstall backup folder"
        placeholder="Full path of another new folder"
        value={path}
        onChange={(value) => {
          setIsConfirming(false);
          setPath(value);
        }}
      />
      {path.trim() !== "" && problem !== null && <StateLine kind="note" text={problem} />}
      <PlanList label="Removes" icon="trash" rows={plan.removes.map((removal) => ({ path: removal.path, detail: removal.what }))} />
      <PlanList label="Keeps" icon="lock" rows={plan.keeps.map((keep) => ({ path: keep.path, detail: keep.why }))} />
      {plan.notes.map((note) => (
        <StateLine key={note} kind="note" text={note} />
      ))}
      <div className="flex flex-wrap items-center justify-end gap-2">
        {isConfirming ? (
          <>
            <span className="mr-auto">{isRemovingData ? "Remove data" : "Keep data"}</span>
            <TextButton disabled={isBusy} onClick={() => setIsConfirming(false)}>Cancel</TextButton>
            <TextButton disabled={!canUninstall} onClick={() => onUninstall(path.trim(), plan.confirmation)}>
              {isRemovingData ? "Confirm removal" : "Confirm uninstall"}
            </TextButton>
          </>
        ) : (
          <TextButton disabled={!canUninstall} onClick={() => setIsConfirming(true)}>Review uninstall</TextButton>
        )}
      </div>
    </>
  );
}

function CommandRow({ row, command }: { row: "restore" | "uninstall"; command: string }) {
  const [copied, setCopied] = useState<{ command: string; isCopied: boolean } | null>(null);
  const setting = settingRow(row);
  const copy = () =>
    void navigator.clipboard.writeText(command).then(
      () => setCopied({ command, isCopied: true }),
      () => setCopied({ command, isCopied: false }),
    );
  return (
    <>
      <SettingRow {...setting}>
        {copied?.command === command && <span className="text-muted">{copied.isCopied ? "Copied" : "Not copied"}</span>}
        <IconButton icon="copy" label="Copy command" onClick={copy} />
      </SettingRow>
      <code aria-label={`${setting.name} command`} className="block rounded-control bg-sunk px-3 py-2 font-mono text-xs leading-relaxed wrap-anywhere">
        {command}
      </code>
    </>
  );
}

type PlanRow = { path: string; detail: string };

function PlanList({ label, icon, rows }: { label: string; icon: IconName; rows: readonly PlanRow[] }) {
  return (
    <ListGroup label={label}>
      {rows.length === 0 && <StateLine kind="note" text="Nothing" />}
      {rows.map((row) => (
        <AccountLine key={row.path} lead={<Icon name={icon} className="mx-1 size-icon-lg text-muted" />} name={row.path} detail={row.detail} />
      ))}
    </ListGroup>
  );
}

import type { BackupTaken, UninstallPlan } from "../settings-api.ts";
import { formatSize } from "./figure-format.ts";

export const BACKUP_FOLDER = "<backup folder>";
export const NEW_BACKUP_FOLDER = "<new backup folder>";

const PLAIN_WORD = /^[A-Za-z0-9_@%+=:,./-]+$/;

export function shellWord(text: string): string {
  return PLAIN_WORD.test(text) ? text : `'${text.replaceAll("'", "'\\''")}'`;
}

const engineAt = (stateDir: string) => ["goblinsd", "--state-dir", shellWord(stateDir)];

const folderOr = (path: string, standIn: string) => (path.trim() === "" ? standIn : shellWord(path.trim()));

export function restoreCommand(stateDir: string, backup: string): string {
  return [...engineAt(stateDir), "restore", "--from", folderOr(backup, BACKUP_FOLDER)].join(" ");
}

export function uninstallCommand(plan: Pick<UninstallPlan, "state_dir" | "install_dir" | "remove_data">, backup: string): string {
  return [
    ...engineAt(plan.state_dir),
    "uninstall",
    ...(plan.install_dir === null ? [] : ["--install-dir", shellWord(plan.install_dir)]),
    ...(plan.remove_data ? ["--remove-data"] : []),
    "--backup",
    folderOr(backup, NEW_BACKUP_FOLDER),
    "--confirm",
  ].join(" ");
}

export function backupPathProblem(path: string, goblinsFolders: readonly (string | null)[], taken: readonly string[] = []): string | null {
  const trimmed = path.trim();
  if (trimmed === "") return "Name a folder";
  if (!trimmed.startsWith("/")) return "Use a full path";
  if (trimmed.split("/").some((part) => part === "." || part === "..")) return "No . or .. in it";
  const isInside = (folder: string) => trimmed === folder || trimmed.startsWith(`${folder}/`);
  if (goblinsFolders.some((folder) => folder !== null && isInside(folder.replace(/\/+$/, "")))) return "Outside Goblins data";
  if (taken.includes(trimmed)) return "Use a new folder";
  return null;
}

export function backupResult(taken: Pick<BackupTaken, "bytes" | "backup">): string {
  return `${formatSize(taken.bytes)} in ${taken.backup}`;
}

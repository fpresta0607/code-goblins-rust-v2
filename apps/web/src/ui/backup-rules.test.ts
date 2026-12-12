import test from "node:test";
import assert from "node:assert/strict";
import { BACKUP_TAKEN, UNINSTALL_PLAN } from "../gallery/settings-fixtures.ts";
import { backupTakenSchema, uninstallPlanSchema } from "../settings-api.ts";
import { backupPathProblem, backupResult, restoreCommand, shellWord, uninstallCommand } from "./backup-rules.ts";

test("the gallery's backup and plan keep the engine's contract", () => {
  assert.ok(backupTakenSchema.safeParse(BACKUP_TAKEN).success);
  assert.ok(uninstallPlanSchema.safeParse(UNINSTALL_PLAN).success);
});

test("a plain path is shown as typed and any other is quoted for the shell", () => {
  assert.equal(shellWord("/home/dana/goblins-backup"), "/home/dana/goblins-backup");
  assert.equal(shellWord("/home/dana/my backups"), "'/home/dana/my backups'");
  assert.equal(shellWord("/home/dana/dana's $HOME"), "'/home/dana/dana'\\''s $HOME'");
});

test("the restore command names the state and the last backup, or a stand-in before one is taken", () => {
  assert.equal(restoreCommand("/home/dana/.goblins", ""), "goblinsd --state-dir /home/dana/.goblins restore --from <backup folder>");
  assert.equal(restoreCommand("/home/dana/.goblins", "/media/disk/goblins 1"), "goblinsd --state-dir /home/dana/.goblins restore --from '/media/disk/goblins 1'");
});

test("the uninstall command carries the plan's install folder and data choice and always confirms with a backup", () => {
  const plain = { state_dir: "/home/dana/.goblins", install_dir: null, remove_data: false };
  assert.equal(uninstallCommand(plain, ""), "goblinsd --state-dir /home/dana/.goblins uninstall --backup <new backup folder> --confirm");
  assert.equal(
    uninstallCommand({ ...plain, install_dir: "/opt/goblins", remove_data: true }, " /media/disk/before-uninstall "),
    "goblinsd --state-dir /home/dana/.goblins uninstall --install-dir /opt/goblins --remove-data --backup /media/disk/before-uninstall --confirm",
  );
});

test("a backup path is a full path outside Goblins data, new and free of dot folders", () => {
  const state = ["/home/dana/.goblins", "/opt/goblins/"];
  assert.equal(backupPathProblem("/media/disk/goblins-backup", state), null);
  assert.equal(backupPathProblem("  ", state), "Name a folder");
  assert.equal(backupPathProblem("goblins-backup", state), "Use a full path");
  assert.equal(backupPathProblem("/media/disk/../goblins", state), "No . or .. in it");
  assert.equal(backupPathProblem("/home/dana/.goblins", state), "Outside Goblins data");
  assert.equal(backupPathProblem("/home/dana/.goblins/backup", state), "Outside Goblins data");
  assert.equal(backupPathProblem("/home/dana/.goblins-backup", state), null, "a sibling folder is outside");
  assert.equal(backupPathProblem("/opt/goblins/backup", state), "Outside Goblins data", "nor inside the installed programs");
  assert.equal(backupPathProblem("/media/disk/taken", [null], ["/media/disk/taken"]), "Use a new folder");
});

test("a finished backup reads as its size and where it went", () => {
  assert.equal(backupResult(BACKUP_TAKEN), `${"14 MB"} in /media/disk/goblins-backup`);
});

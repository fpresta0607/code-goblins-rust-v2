# Private state snapshots and recovery

The engine's own `goblinsd backup` and `goblinsd restore` are the way to back up and restore state; [capabilities](capabilities.md#state-backup-restore-and-uninstall) describes them.
The script below came first and writes a different format, kept for inspecting state by hand.

Before changing installed versions, settle active work and stop the controller deliberately. The snapshot utility takes the same exclusive controller lock and refuses a live or stale controller connection. SQLite's backup API reads committed state, including a retained WAL, without copying a live database/WAL pair. The snapshot is owner-only, non-overwriting and checksummed.

```sh
mkdir -m 700 "$HOME/goblins-private-backups"
python3 scripts/state-snapshot.py create \
  --state-dir "$HOME/.local/state/goblins-v2" \
  --output "$HOME/goblins-private-backups/before-upgrade"
python3 scripts/state-snapshot.py verify \
  --snapshot "$HOME/goblins-private-backups/before-upgrade"
```

The destination uses non-runtime filenames for the committed database, installation identity and optional dispatch policy. Its manifest is written last. Verification checks private permissions, exact file inventory, hashes, size, application ID, schema, SQLite integrity, foreign keys and installation UUID. This detects corruption, not an adversary able to rewrite the entire private directory.

The database can contain confidential project data, chat text, tool data and account references. Keep snapshots private on a local preferably encrypted filesystem. This utility does not encrypt them. Git repositories, unlanded work, Herdr runtime state, host-managed provider credentials, external artifacts and browser profiles need separate backups.

**Forensic recovery only.** Do not use the snapshot directory as a controller state directory, rename its database into an active installation or automatically replay historical work. Reconcile possibly executed operations, later delivery receipts, scheduled work, leases and retained Herdr jobs before any restore. Creating or verifying a snapshot does not start a controller or authorize recovery actions. `goblinsd restore` does not read this snapshot format. Migration qualification remains open.

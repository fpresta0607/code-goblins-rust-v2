import test from "node:test";
import assert from "node:assert/strict";
import { DOCTOR } from "../gallery/settings-fixtures.ts";
import type { DoctorReport } from "../settings-api.ts";
import { diagnosticChecks } from "./diagnostics-rules.ts";

const shown = (report: DoctorReport) => diagnosticChecks(report).map(({ name, result, detail }) => [name, result, detail]);

test("each check the doctor reports is one row with its state and one line", () => {
  assert.deepEqual(shown(DOCTOR), [
    ["Engine", "passed", "0.1.0, linux x86_64"],
    ["Runtime", "not_run", "herdr-core 0.1.23"],
    ["Memory", "passed", "9.6 GB free of 16 GB"],
    ["Disk", "passed", "120 GB free"],
    ["Hard limits", "not_run", "systemd-run is not on this computer"],
    ["Dictation", "not_run", "not set up"],
    ["atlas", "passed", "routes to claude-code"],
    ["shop-api", "failed", "no enabled harness offers structured chat"],
  ]);
});

test("every row has its own id", () => {
  const ids = diagnosticChecks(DOCTOR).map((check) => check.id);
  assert.deepEqual(ids, [...new Set(ids)]);
});

test("a figure the engine could not measure is shown as not measured, never as a pass", () => {
  const unmeasured = { ...DOCTOR, resources: { ...DOCTOR.resources, snapshot: { total_memory_bytes: null, available_memory_bytes: 1, disk_available_bytes: null } } };
  const rows = shown(unmeasured);
  assert.deepEqual(rows[2], ["Memory", "not_run", "not measured"]);
  assert.deepEqual(rows[3], ["Disk", "not_run", "not measured"]);
});

test("enforced limits and set-up dictation pass with what the engine names", () => {
  const ready = { ...DOCTOR, resources: { ...DOCTOR.resources, enforcement: { available: true, backend: "systemd", reason: null } }, dictation: { configuration_ready: true } };
  const rows = shown(ready);
  assert.deepEqual(rows[4], ["Hard limits", "passed", "systemd"]);
  assert.deepEqual(rows[5], ["Dictation", "passed", "set up"]);
});

test("a project fails when its route errs, its agent profiles err, or no agent fits", () => {
  const harnesses: DoctorReport["harnesses"] = [
    { project_id: "a", routing: { selected_profile_id: "codex" }, error: null, acp_error: "the profile file is unreadable" },
    { project_id: "b", routing: { selected_profile_id: null }, error: null, acp_error: null },
    { project_id: "c", routing: null, error: "the catalog is empty", acp_error: null },
  ];
  assert.deepEqual(shown({ ...DOCTOR, harnesses }).slice(6), [
    ["a", "failed", "the profile file is unreadable"],
    ["b", "failed", "no agent fits"],
    ["c", "failed", "the catalog is empty"],
  ]);
});

test("a computer with no projects shows only its own checks", () => {
  assert.equal(diagnosticChecks({ ...DOCTOR, harnesses: [] }).length, 6);
});

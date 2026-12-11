import test from "node:test";
import assert from "node:assert/strict";
import { DOCTOR } from "../gallery/settings-fixtures.ts";
import type { DoctorReport, ProjectRef } from "../settings-api.ts";
import { diagnosticChecks } from "./diagnostics-rules.ts";

const shown = (report: DoctorReport, projects: readonly ProjectRef[] = []) => diagnosticChecks(report, projects).map(({ name, result, detail }) => [name, result, detail]);

test("each check the doctor reports is one row with its state and one line", () => {
  assert.deepEqual(shown(DOCTOR), [
    ["Engine", "passed", "0.1.0, linux x86_64"],
    ["Runtime", "not_run", "needs herdr-core 0.1.23"],
    ["Memory", "passed", "9.6 GB free of 16 GB"],
    ["Disk", "passed", "120 GB free"],
    ["Hard limits", "not_run", "systemd-run is not on this computer"],
    ["Dictation", "not_run", "not set up"],
    ["atlas", "passed", "routes to claude-code"],
    ["shop-api", "failed", "no agent fits"],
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

test("disk below the policy floor fails and names the floor", () => {
  const low = { ...DOCTOR, resources: { ...DOCTOR.resources, snapshot: { ...DOCTOR.resources.snapshot, disk_available_bytes: 400_000_000 } } };
  assert.deepEqual(shown(low)[3], ["Disk", "failed", "400 MB free, below the 1 GB floor"]);
  const noPolicy = { ...low, resources: { ...low.resources, policy: null } };
  assert.deepEqual(shown(noPolicy)[3], ["Disk", "passed", "400 MB free"]);
});

test("memory fails when none is left for jobs, even with memory free", () => {
  const full = { ...DOCTOR, resources: { ...DOCTOR.resources, budget: { memory_available_for_jobs_bytes: 0 } } };
  assert.deepEqual(shown(full)[2], ["Memory", "failed", "9.6 GB free of 16 GB, none left for jobs"]);
  const unknown = { ...DOCTOR, resources: { ...DOCTOR.resources, budget: { memory_available_for_jobs_bytes: null } } };
  assert.deepEqual(shown(unknown)[2], ["Memory", "passed", "9.6 GB free of 16 GB"]);
});

test("a project row shows the project's name, and its id only when the list does not have it", () => {
  const harnesses: DoctorReport["harnesses"] = [
    { project_id: "project-7c1e9a40-5b2d-4f8e-9a61-3d0c2e8b4f17", routing: { selected_profile_id: "codex" }, error: null, acp_error: null },
    { project_id: "project-unlisted", routing: { selected_profile_id: "codex" }, error: null, acp_error: null },
  ];
  const projects = [{ id: "project-7c1e9a40-5b2d-4f8e-9a61-3d0c2e8b4f17", name: "Checkout" }];
  const rows = diagnosticChecks({ ...DOCTOR, harnesses }, projects).slice(6);
  assert.deepEqual(rows.map(({ id, name }) => [id, name]), [
    ["route:project-7c1e9a40-5b2d-4f8e-9a61-3d0c2e8b4f17", "Checkout"],
    ["route:project-unlisted", "project-unlisted"],
  ]);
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

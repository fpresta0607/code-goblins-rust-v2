import type { DoctorReport, ProjectRef } from "../settings-api";
import type { CheckResult } from "./check-result.ts";
import { formatSize } from "./figure-format.ts";

export type DiagnosticCheck = { id: string; name: string; result: CheckResult; detail: string };

type ProjectRoute = DoctorReport["harnesses"][number];

type Resources = DoctorReport["resources"];

function memoryCheck({ snapshot, budget }: Resources): DiagnosticCheck {
  const { total_memory_bytes: total, available_memory_bytes: free } = snapshot;
  if (total == null || free == null) return { id: "memory", name: "Memory", result: "not_run", detail: "not measured" };
  const figures = `${formatSize(free)} free of ${formatSize(total)}`;
  if (budget?.memory_available_for_jobs_bytes === 0) return { id: "memory", name: "Memory", result: "failed", detail: `${figures}, none left for jobs` };
  return { id: "memory", name: "Memory", result: "passed", detail: figures };
}

function diskCheck({ snapshot, policy }: Resources): DiagnosticCheck {
  const free = snapshot.disk_available_bytes;
  if (free == null) return { id: "disk", name: "Disk", result: "not_run", detail: "not measured" };
  const floor = policy?.disk_floor_bytes;
  if (floor != null && free < floor) return { id: "disk", name: "Disk", result: "failed", detail: `${formatSize(free)} free, below the ${formatSize(floor)} floor` };
  return { id: "disk", name: "Disk", result: "passed", detail: `${formatSize(free)} free` };
}

function limitsCheck({ available, backend, reason }: DoctorReport["resources"]["enforcement"]): DiagnosticCheck {
  if (available) return { id: "limits", name: "Hard limits", result: "passed", detail: backend ?? "available" };
  return { id: "limits", name: "Hard limits", result: "not_run", detail: reason ?? "unavailable" };
}

function routeCheck({ project_id, routing, error, acp_error }: ProjectRoute, projects: readonly ProjectRef[]): DiagnosticCheck {
  const name = projects.find((project) => project.id === project_id)?.name ?? project_id;
  const check = { id: `route:${project_id}`, name };
  const problem = error ?? acp_error;
  if (problem) return { ...check, result: "failed", detail: problem };
  const selected = routing?.selected_profile_id;
  if (!selected) return { ...check, result: "failed", detail: "no agent fits" };
  return { ...check, result: "passed", detail: `routes to ${selected}` };
}

export function diagnosticChecks(report: DoctorReport, projects: readonly ProjectRef[] = []): DiagnosticCheck[] {
  const { resources } = report;
  return [
    { id: "engine", name: "Engine", result: "passed", detail: `${report.version}, ${report.platform} ${report.architecture}` },
    { id: "runtime", name: "Runtime", result: "not_run", detail: `needs ${report.runtime.name} ${report.runtime.required_version}` },
    memoryCheck(resources),
    diskCheck(resources),
    limitsCheck(resources.enforcement),
    { id: "dictation", name: "Dictation", result: report.dictation.configuration_ready ? "passed" : "not_run", detail: report.dictation.configuration_ready ? "set up" : "not set up" },
    ...report.harnesses.map((route) => routeCheck(route, projects)),
  ];
}

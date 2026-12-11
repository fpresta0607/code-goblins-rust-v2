import type { DoctorReport } from "../settings-api";
import type { CheckResult } from "./check-result.ts";
import { formatSize } from "./figure-format.ts";

export type DiagnosticCheck = { id: string; name: string; result: CheckResult; detail: string };

type ProjectRoute = DoctorReport["harnesses"][number];

function memoryCheck({ total_memory_bytes: total, available_memory_bytes: free }: DoctorReport["resources"]["snapshot"]): DiagnosticCheck {
  if (total == null || free == null) return { id: "memory", name: "Memory", result: "not_run", detail: "not measured" };
  return { id: "memory", name: "Memory", result: "passed", detail: `${formatSize(free)} free of ${formatSize(total)}` };
}

function diskCheck({ disk_available_bytes: free }: DoctorReport["resources"]["snapshot"]): DiagnosticCheck {
  if (free == null) return { id: "disk", name: "Disk", result: "not_run", detail: "not measured" };
  return { id: "disk", name: "Disk", result: "passed", detail: `${formatSize(free)} free` };
}

function limitsCheck({ available, backend, reason }: DoctorReport["resources"]["enforcement"]): DiagnosticCheck {
  if (available) return { id: "limits", name: "Hard limits", result: "passed", detail: backend ?? "available" };
  return { id: "limits", name: "Hard limits", result: "not_run", detail: reason ?? "unavailable" };
}

function routeCheck({ project_id, routing, error, acp_error }: ProjectRoute): DiagnosticCheck {
  const check = { id: `route:${project_id}`, name: project_id };
  const problem = error ?? acp_error;
  if (problem) return { ...check, result: "failed", detail: problem };
  const selected = routing?.selected_profile_id;
  if (!selected) return { ...check, result: "failed", detail: "no agent fits" };
  return { ...check, result: "passed", detail: `routes to ${selected}` };
}

export function diagnosticChecks(report: DoctorReport): DiagnosticCheck[] {
  const { snapshot, enforcement } = report.resources;
  return [
    { id: "engine", name: "Engine", result: "passed", detail: `${report.version}, ${report.platform} ${report.architecture}` },
    { id: "runtime", name: "Runtime", result: "not_run", detail: `${report.runtime.name} ${report.runtime.required_version}` },
    memoryCheck(snapshot),
    diskCheck(snapshot),
    limitsCheck(enforcement),
    { id: "dictation", name: "Dictation", result: report.dictation.configuration_ready ? "passed" : "not_run", detail: report.dictation.configuration_ready ? "set up" : "not set up" },
    ...report.harnesses.map(routeCheck),
  ];
}

export type JsonObject = Record<string, unknown>;
export interface ResourceRequest {
  memory_bytes: number;
  cpu_slots: number;
  disk_bytes: number;
  max_processes: number;
  enforcement: "admission_only" | "required";
}
export interface Session {
  id: string;
  core_id: string | null;
  address: string | null;
  launch_state: string;
  cwd: string;
  reservation_held: boolean;
  last_error: string | null;
  resources: ResourceRequest;
  priority: number;
  queue_reasons: { code: string; message: string }[];
  terminal: JsonObject | null;
  verification: string;
  created_at_ms: number;
  updated_at_ms: number;
  unresolved_operations?: {
    operation_id: string;
    kind: string;
    state: string;
  }[];
}
export interface Overview {
  snapshot: {
    measured_at_ms: number;
    total_memory_bytes: number | null;
    available_memory_bytes: number | null;
    logical_cpus: number | null;
    cpu_usage_percent: number | null;
    disk_available_bytes: number | null;
    disk_path: string;
    measurement_scope: string;
    notes: string[];
  };
  policy: { max_concurrent_jobs: number };
  budget: {
    host_memory_reserve_bytes: number | null;
    memory_budget_bytes: number | null;
    memory_reserved_bytes: number;
    memory_available_for_jobs_bytes: number | null;
    cpu_slot_budget: number | null;
    cpu_slots_reserved: number;
    disk_reserved_bytes: number;
  };
  active_jobs: number;
  queued_jobs: number;
  enforcement: {
    available: boolean;
    backend: string | null;
    reason: string | null;
  };
}
export interface StartRequest {
  id: string;
  cwd: string;
  argv: string[];
  resources: ResourceRequest;
  priority: number;
}
export interface TerminalRead {
  text: string;
  complete: boolean;
  how: string;
  why?: string;
}
export interface Workflow {
  id: string;
  title: string | null;
  state: string;
  verification: string;
  nodes: {
    id: string;
    depends_on: string[];
    session_id: string | null;
    state: string;
    exit_code: number | null;
    last_error: string | null;
    approval_message: string | null;
  }[];
}

export class ApiError extends Error {
  readonly status: number;
  constructor(message: string, status: number) {
    super(message);
    this.status = status;
  }
}

export const object = (value: unknown): JsonObject => {
  if (typeof value !== "object" || value === null || Array.isArray(value))
    throw new Error("The controller returned an invalid response.");
  return value as JsonObject;
};

export function parseSessions(value: unknown): Session[] {
  const sessions = object(value).sessions;
  if (!Array.isArray(sessions))
    throw new Error("The controller did not return sessions.");
  return sessions.map((value) => {
    const session = object(value);
    if (
      typeof session.id !== "string" ||
      typeof session.launch_state !== "string" ||
      typeof session.verification !== "string" ||
      !Array.isArray(session.queue_reasons)
    )
      throw new Error(
        "The session response is incompatible with this Home build.",
      );
    return session as unknown as Session;
  });
}

export function parseOverview(value: unknown): Overview {
  const overview = object(value);
  object(overview.snapshot);
  object(overview.policy);
  object(overview.budget);
  object(overview.enforcement);
  if (
    typeof overview.active_jobs !== "number" ||
    typeof overview.queued_jobs !== "number"
  )
    throw new Error("The controller did not return resource usage.");
  return overview as unknown as Overview;
}

export function parseWorkflows(value: unknown): Workflow[] {
  const workflows = object(value).workflows;
  if (!Array.isArray(workflows))
    throw new Error("The controller did not return workflows.");
  return workflows.map((value) => {
    const workflow = object(value);
    if (
      typeof workflow.id !== "string" ||
      typeof workflow.state !== "string" ||
      typeof workflow.verification !== "string" ||
      !Array.isArray(workflow.nodes)
    )
      throw new Error(
        "The workflow response is incompatible with this Home build.",
      );
    return workflow as unknown as Workflow;
  });
}

export function createRequester(token: string) {
  return async function request(
    path: string,
    body?: unknown,
    signal?: AbortSignal,
  ): Promise<unknown> {
    if (!token)
      throw new Error("Open Home from the running Goblins controller.");
    const response = await fetch(`/v2${path}`, {
      method: body === undefined ? "GET" : "POST",
      signal,
      redirect: "error",
      cache: "no-store",
      headers: {
        "X-Goblins-Token": token,
        ...(body !== undefined ? { "Content-Type": "application/json" } : {}),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const responseText = await response.text();
    let value: unknown;
    try {
      value = JSON.parse(responseText);
    } catch {
      throw new ApiError(
        response.ok
          ? "The controller returned an invalid response."
          : responseText || `Request failed (${response.status}).`,
        response.status,
      );
    }
    if (!response.ok) {
      const message = object(value).error;
      throw new ApiError(
        typeof message === "string"
          ? message
          : `Request failed (${response.status}).`,
        response.status,
      );
    }
    return value;
  };
}

export const SOCKET_TICKET = /^[A-Za-z0-9._~-]+$/;

export function socketUrl(path: string, pageAddress: string): string {
  const url = new URL(path, pageAddress);
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  return url.href;
}

export function createClient(token: string) {
  const request = createRequester(token);
  return {
    sessions: async (signal?: AbortSignal) =>
      parseSessions(await request("/sessions", undefined, signal)),
    resources: async (signal?: AbortSignal) =>
      parseOverview(await request("/resources", undefined, signal)),
    workflows: async (signal?: AbortSignal) =>
      parseWorkflows(await request("/workflows", undefined, signal)),
    workflowAction: (id: string, action: "cancel" | "approve", node?: string) =>
      request(
        `/workflows/${encodeURIComponent(id)}/${action === "approve" ? `nodes/${encodeURIComponent(node || "")}/approve` : "cancel"}`,
        {},
      ),
    start: async (body: StartRequest) =>
      object(await request("/sessions", body)).session as Session,
    read: async (id: string, signal?: AbortSignal) =>
      object(
        await request(
          `/sessions/${encodeURIComponent(id)}/read?lines=100`,
          undefined,
          signal,
        ),
      ) as unknown as TerminalRead,
    action: (
      id: string,
      action: "send" | "interrupt" | "kill",
      operation: string,
      text?: string,
    ) =>
      request(`/sessions/${encodeURIComponent(id)}/${action}`, {
        operation_id: operation,
        ...(text !== undefined ? { text } : {}),
      }),
    acknowledge: (id: string, operation: string, note: string) =>
      request(
        `/sessions/${encodeURIComponent(id)}/operations/${encodeURIComponent(operation)}/acknowledge`,
        { note },
      ),
  };
}
export type Client = ReturnType<typeof createClient>;

export function bytes(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value)) return "Unknown";
  if (value >= 1024 ** 3) return `${(value / 1024 ** 3).toFixed(1)} GiB`;
  return `${Math.round(value / 1024 ** 2)} MiB`;
}

export function statusLabel(
  session: Pick<Session, "launch_state" | "terminal">,
): string {
  if (session.launch_state === "finished") return "Finished";
  if (session.launch_state === "uncertain") return "Needs reconciliation";
  if (
    session.launch_state === "running" &&
    session.terminal?.reason === "spawn_pending"
  )
    return "Starting";
  return session.launch_state
    .replaceAll("_", " ")
    .replace(/^./, (c) => c.toUpperCase());
}

import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import {
  ApiError,
  createClient,
  createRequester,
  object,
  type ResourceRequest,
  type Session,
} from "./client.ts";
import { fileNameHeader, MAX_ATTACHMENTS, type StoredAttachment } from "./chat-attachments.ts";
import { observeJournal } from "./agui-observation.ts";
import { reviseInputSchema, reviseReplySchema, type ReviseInput } from "./plan-notes.ts";

export interface SshProfile {
  id: string; label: string; hostname: string; username: string; port: number;
}
export interface SshHost {
  profile: SshProfile; enabled: boolean;
  attempts: {id: string; state: string; session_exists: boolean}[];
}
export interface WorkerHost {
  id: string; enabled: boolean; max_jobs: number; project_ids: string[];
  sample: {observed_at_ms: number; free_memory_mib: number; free_disk_mib: number; free_cpu_slots: number} | null;
  sample_fresh: boolean; active_leases: number; uncertain_leases: number;
}
export interface Project {
  id: string;
  name: string;
  cwd: string;
  created_at_ms: number;
}
export interface TaskRecord {
  id: string;
  project_id: string;
  title: string;
  state: string;
  worktree: {
    id: string;
    project_id: string;
    path: string;
    base_head: string;
    state: string;
  } | null;
  worktree_project_id: string;
  steps: {
    id: string;
    kind: string;
    state: string;
    chat_id?: string | null;
    turn_id?: string | null;
    gate_id?: string | null;
    summary?: string | null;
  }[];
  routing?: Record<string, {
    wanted: string; selected: string; profile_id: string; vendor: string;
    model: string; effort?: string | null; notes: string[];
  }>;
  skill_digests?: Record<string, string>;
  repairs_used: number;
  repair_epoch?: number;
  lifetime_repairs?: number;
  repairs_by_signature: Record<string, number>;
  freshness_restarts: number;
  gate_id?: string | null;
  verified_fingerprint?: string | null;
  plan?: string | null;
  review?: {
    verdict: "approved" | "changes_requested";
    summary: string;
    findings: string[];
  } | null;
  cleanup: "retained" | "pending" | "removed";
  last_error?: string | null;
  waiting_reason?: string | null;
  created_at_ms: number;
  updated_at_ms: number;
}
export interface AccountQuotaStatus {
  profile_id: string;
  model: string;
  lanes: string[];
  windows: { window: string; remaining_percent: number; observed_at_ms: number; resets_at_ms: number | null; fresh: boolean }[];
  minimum_fresh_percent: number | null;
  state: "at_reserve" | "observed_above_reserve" | "unknown" | "stale_or_reset";
  start_floor_percent: number;
  require_fresh_quota: boolean;
}
export interface SkillSummary {
  name: string;
  stages: string[];
  sha256: string;
  automatic: boolean;
}
export interface TaskRequest {
  id: string;
  project_id: string;
  title: string;
  instruction: string;
  base: string;
  worker: { selection: RouteSelection; model?: string };
  reviewer: { selection: RouteSelection; model?: string };
  gate: { argv: string[]; environment_digest?: string };
  repair_budget: { per_signature: number; total: number };
  skills?: string[];
}
export interface PortfolioNode {
  id: string;
  task_id: string;
  project_id: string;
  title: string;
  priority: number;
  depends_on: string[];
  phase: "pending" | "dispatching" | "linked" | "uncertain" | "stopped";
  task_state: string | null;
  reason: string | null;
}
export interface PortfolioPlan {
  id: string;
  title: string;
  max_active: number;
  deadline_ms: number | null;
  total_runs: number;
  stopped: boolean;
  runs: { number: number; due_at_ms: number; completed_at_ms: number | null; nodes: PortfolioNode[] }[];
}
export interface PortfolioSpec {
  id: string;
  title: string;
  max_active: number;
  not_before_ms?: number;
  deadline_ms?: number;
  repeat?: { runs: number; interval_seconds: number };
  nodes: { id: string; priority?: number; depends_on?: string[]; task: Omit<TaskRequest, "id"> }[];
  questions?: unknown;
}
const proposalAnswerFields = {
  state: z.enum(["pending", "approved", "declined", "revising"]),
  resolved_at_ms: z.number().optional(),
  note: z.string().optional(),
};
const proposalSummarySchema = z.object({
  id: z.string(),
  chat_id: z.string(),
  created_at_ms: z.number(),
  plan_id: z.string(),
  title: z.string(),
  node_count: z.number(),
  project_ids: boundedArray(z.string(), 32),
  revision: z.number().int().positive().optional(),
  ...proposalAnswerFields,
});
export type PortfolioProposalSummary = z.infer<typeof proposalSummarySchema>;
const proposalAnswerSchema = z.object({ id: z.string(), ...proposalAnswerFields });
export type ProposalAnswer = z.infer<typeof proposalAnswerSchema>;
export const DECLINE_NOTE_MAX_BYTES = 512;
export interface PortfolioProposal {
  id: string;
  chat_id: string;
  created_at_ms: number;
  spec: PortfolioSpec;
}
export interface MobileDevice {
  id: string;
  label: string;
  project_ids: string[];
  portfolio_ceo?: boolean;
  created_at_ms: number;
  expires_at_ms: number;
  status: "pending" | "paired" | "expired" | "revoked";
}
export interface MobileDevices {
  origin: string | null;
  devices: MobileDevice[];
}
export interface MobilePairTicket {
  origin: string;
  ticket: { code: string; device: MobileDevice };
}
export interface ProjectFile {
  path: string;
  kind: "file";
}
export interface FileContent {
  path: string;
  content: string;
  sha256: string;
}
export interface Changes {
  head: string | null;
  branch: string | null;
  summary: string;
  diff: string;
  truncated: boolean;
}
export interface ContextEntry {
  id: string;
  title: string;
  body: string;
  updated_at_ms: number;
  project_id?: string;
}
export interface RepositorySnapshot {
  head: string;
  indexed_at_ms: number;
  indexed_files: number;
  indexed_bytes: number;
  skipped_files: number;
}
export interface RepositorySearch {
  current_head: string;
  snapshot: RepositorySnapshot | null;
  stale: boolean;
  hits: { path: string; excerpt: string }[];
}
export interface Gate {
  id: string;
  project_id: string;
  session_id: string;
  status: string;
  command: string[];
  verified_fingerprint: unknown;
  head: string | null;
  created_at_ms: number;
  updated_at_ms: number;
  error: string | null;
}
export interface Ship {
  operation_id: string;
  project_id: string;
  gate_id: string;
  head: string;
  state: "pending" | "created" | "uncertain";
  url: string | null;
  error: string | null;
  created_at_ms: number;
  fence: number;
}
export interface Commit {
  operation_id: string;
  project_id: string;
  branch: string;
  state: "pending" | "committed" | "uncertain";
  head: string | null;
  fingerprint: string;
  error: string | null;
  fence: number;
  created_at_ms: number;
}
export interface Merge {
  operation_id: string;
  project_id: string;
  gate_id: string;
  head: string;
  url: string;
  state: "pending" | "requested" | "merged" | "uncertain" | "head_changed";
  auto: boolean;
  error: string | null;
  fence: number;
  created_at_ms: number;
}
export interface ChatTurn {
  id: string;
  session_id: string;
  state: string;
  text: string;
  provider_session_id?: string | null;
  exit_code?: number | null;
  error?: string | null;
  created_at_ms: number;
  updated_at_ms: number;
}
export interface QueuedMessage {
  id: string;
  text: string;
  state: "pending" | "dispatched" | "cancelled";
  revision: number;
  priority: number;
  created_at_ms: number;
  updated_at_ms: number;
  blocked_reason?: string | null;
}
export type QueueAction =
  | {action: "edit"; expected_revision: number; text: string}
  | {action: "cancel" | "send_next"; expected_revision: number};
export interface SteeringOperation {
  id: string;
  turn_id: string;
  state: "pending" | "accepted" | "rejected" | "not_sent" | "uncertain";
}
export interface Chat {
  id: string;
  name?: string | null;
  title?: string | null;
  kind: "claude_code" | "codex" | "pi" | "acp";
  cwd: string;
  model?: string | null;
  sandbox?: SandboxMode;
  permissions?: ChatPermissions;
  usage?: unknown;
  activity?: unknown;
  created_at_ms: number;
  updated_at_ms: number;
  turns: ChatTurn[];
  takeovers?: ChatTakeover[];
  message_queue?: QueuedMessage[];
  live_steering?: { turn_id: string; available: boolean; operations: SteeringOperation[] };
}
export interface ChatTakeover {
  operation_id: string;
  session_id: string;
  provider_session_id: string;
  state: string;
  exit_code?: number | null;
  error?: string | null;
  created_at_ms: number;
  updated_at_ms: number;
}
export interface ChatEvent {
  seq: number;
  turn_id: string;
  kind: string;
  text?: string | null;
  data: Record<string, unknown>;
  created_at_ms: number;
}
export type ExecutionTarget = "auto" | "local" | "remote" | "cloud";

export type RouteSelection =
  { mode: "auto" } | { mode: "explicit"; profile_id: string };
export interface CatalogItem {
  id: string;
  name?: string;
  label?: string;
  enabled?: boolean;
  [field: string]: unknown;
}
export interface CatalogDocument {
  harnesses: CatalogItem[];
  auth_profiles: CatalogItem[];
  environments: CatalogItem[];
  mcp_servers: CatalogItem[];
  browsers: CatalogItem[];
  [field: string]: unknown;
}
export interface Catalog {
  schema_version?: number;
  revision: number;
  document: CatalogDocument;
  runtime?: {
    harness_drivers: {
      vendor: string;
      protocol: string;
      capabilities: string[];
    }[];
    mcp_transports: string[];
    browser_controls: string[];
    [field: string]: unknown;
  };
}
export interface McpTool {
  name: string;
  description?: string;
  inputSchema: Record<string, unknown>;
}
export interface McpCall {
  operation_id: string;
  project_id: string;
  server_id: string;
  tool: string;
  state: "awaiting_approval" | "pending" | "complete" | "uncertain" | "denied";
  result: unknown;
  error: string | null;
}
const fileChangeSchema = z.object({
  path: z.string(),
  old_text: z.string().nullable(),
  new_text: z.string().nullable(),
  is_cut: z.boolean(),
});

const permissionSchema = z.object({
  id: z.string(),
  chat_id: z.string(),
  turn_id: z.string(),
  title: z.string(),
  tool_kind: z.string(),
  command: z.string().nullable(),
  raw_input: z.string().nullable(),
  folder: z.string(),
  paths: boundedArray(z.string(), 64),
  paths_unknown: z.boolean(),
  changes: boundedArray(fileChangeSchema, 4),
  is_whole: z.boolean(),
  has_hidden_characters: z.boolean(),
  is_outside_sandbox: z.boolean(),
  can_allow_in_chat: z.boolean(),
  options: boundedArray(z.object({ index: z.number().int().nonnegative(), kind: z.enum(["allow_once", "reject_once"]), label: z.string() }), 16),
  created_at_ms: z.number(),
});

const chatPermissionsSchema = z.object({
  mode: z.enum(["supervised", "auto_accept_edits", "full_access"]),
  allowed_in_chat: boundedArray(z.string(), 64),
});

export type FileChange = z.infer<typeof fileChangeSchema>;
export type AcpPermission = z.infer<typeof permissionSchema>;
export type ChatPermissions = z.infer<typeof chatPermissionsSchema>;
export type ApprovalMode = ChatPermissions["mode"];
export type DecisionScope = "once" | "chat";

const chatPermissionFields = z.object({ permissions: chatPermissionsSchema.optional() });

function checkChatPermissions(chat: Chat) {
  checked(chatPermissionFields, chat);
  return chat;
}

export interface CommandRecord {
  id: string;
  chat_id: string;
  command: string;
  cwd: string;
  sandbox: SandboxMode;
  session_id: string;
  created_at_ms: number;
}

export type SandboxMode = "project_readonly" | "project_write" | "outside_sandbox";

export interface AcpListing {
  id: string;
  name: string;
  version: string;
  description: string;
  distributions: string[];
}
export interface CeoBinding { project_id: string; chat_id: string }
const ceoStatusSchema = z.object({
  ceo: z.object({ project_id: z.string(), chat_id: z.string() }).nullable(),
  wake: z.object({ last_error: z.string().nullable() }).optional(),
});

const ownerDecisionSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("choice"), index: z.number().int().nonnegative() }),
  z.object({ kind: z.literal("custom"), text: z.string() }),
  z.object({ kind: z.literal("skip") }),
]);
const annotationSchema = z.object({ target: z.string(), label: z.string(), note: z.string() });
const ownerAnswerSchema = z.union([
  ownerDecisionSchema,
  z.object({ kind: z.literal("annotated"), decision: ownerDecisionSchema, annotations: boundedArray(annotationSchema, 16, 1) }),
]);
const correctionSchema = z.object({ revision: z.number().int().positive(), text: z.string(), created_at_ms: z.number() });
const ownerQuestionSchema = z.object({
  can_attach: z.boolean().optional(),
  chat_id: z.string().optional(),
  corrections: boundedArray(correctionSchema, 1024).optional(),
  id: z.string(),
  project_id: z.string(),
  prompt: z.string(),
  choices: boundedArray(z.string(), 12),
  recommended: z.number().int().nonnegative().nullable(),
  answer: ownerAnswerSchema.nullable(),
  created_at_ms: z.number(),
});
const questionsSchema = z.object({ questions: boundedArray(ownerQuestionSchema, 10_000) });
export type OwnerDecision = z.infer<typeof ownerDecisionSchema>;
export type DecisionAnnotation = z.infer<typeof annotationSchema>;
export type OwnerAnswer = z.infer<typeof ownerAnswerSchema>;
export type OwnerQuestion = z.infer<typeof ownerQuestionSchema>;

export interface Approval {
  operation_id: string;
  project_id: string;
  server_id: string;
  tool: string;
  state: string;
  arguments: Record<string, unknown>;
  created_at_ms: number;
}
export interface RouteDecision {
  catalog_revision: number;
  project_dir: string;
  selected_profile_id: string | null;
  candidates: {
    profile_id: string;
    label: string;
    vendor: string;
    protocol: string;
    eligible: boolean;
    rank: number;
    declared_capabilities: string[];
    effective_capabilities: string[];
    reasons: { code: string; severity: string; message: string }[];
  }[];
}

export interface AcpDoctorReport {
  catalog_revision: number;
  harnesses: {
    project_id: string;
    acp_profiles?: RouteDecision["candidates"] | null;
    acp_error?: string | null;
    acp_catalog_revision?: number;
    acp_qualification?: string;
  }[];
}

function list<T>(value: unknown, key: string): T[] {
  const rows = object(value)[key];
  if (!Array.isArray(rows))
    throw new Error(`The controller did not return ${key}.`);
  return rows as T[];
}
function record<T>(value: unknown, key: string): T {
  return object(object(value)[key]) as T;
}
function checked<Output>(schema: z.ZodType<Output, z.ZodTypeDef, unknown>, value: unknown): Output {
  const result = schema.safeParse(value);
  if (!result.success) throw new Error("The controller returned a response this build does not understand.");
  return result.data;
}
const segment = encodeURIComponent;
const attachmentSchema = z.object({
  id: z.string().regex(/^[0-9a-f]{64}$/),
  name: z.string().min(1),
  kind: z.enum(["image", "text", "file"]),
  bytes: z.number().int().nonnegative(),
});

const answerAttachments = boundedArray(attachmentSchema.shape.id, MAX_ATTACHMENTS);

/** Every pane uses this authenticated controller client; layout storage never owns runtime work. */
export interface SpeechEntry { id: string; text: string; created_at_ms: number }
export interface SpeechHistory {
  status: { configuration_ready: boolean; engine: string; message: string };
  entries: SpeechEntry[];
}

export function createWorkspaceClient(token: string) {
  const request = createRequester(token);
  return {
    ...createClient(token),
    sshHosts: async (project: string, signal?: AbortSignal) =>
      list<SshHost>(await request(`/projects/${segment(project)}/quick-connect/ssh`, undefined, signal), "hosts"),
    saveSshHost: async (project: string, profile: SshProfile) =>
      list<SshHost>(await request(`/projects/${segment(project)}/quick-connect/ssh`, profile), "hosts"),
    openSsh: async (project: string, host: string, operation_id: string) =>
      record<Session>(await request(`/projects/${segment(project)}/quick-connect/ssh/${segment(host)}/open`, {operation_id}), "session"),
    revokeSsh: (project: string, host: string) =>
      request(`/projects/${segment(project)}/quick-connect/ssh/${segment(host)}/revoke`, {}),
    workerHosts: async (project: string, signal?: AbortSignal) =>
      list<WorkerHost>(await request(`/projects/${segment(project)}/quick-connect/workers`, undefined, signal), "workers"),
    revokeWorker: (id: string) => request(`/quick-connect/workers/${segment(id)}/revoke`, {}),
    speechHistory: async (project: string, signal?: AbortSignal) =>
      object(await request(`/projects/${segment(project)}/speech`, undefined, signal)) as unknown as SpeechHistory,
    recognizeSpeech: async (project: string, wav: Blob, signal?: AbortSignal) => {
      if (!token) throw new Error("Open Home from the local controller.");
      const response = await fetch(`/v2/projects/${segment(project)}/speech`, {
        method: "POST", body: wav, signal, cache: "no-store", redirect: "error",
        headers: {"X-Goblins-Token":token,"Content-Type":"audio/wav"},
      });
      const value = object(await response.json());
      if (!response.ok) throw new Error(typeof value.error === "string" ? value.error : "Dictation failed.");
      return record<SpeechEntry>(value,"entry");
    },
    deleteSpeech: (project: string, id: string) =>
      request(`/projects/${segment(project)}/speech/${segment(id)}/delete`, {}),
    commit: async (
      project: string,
      input: {
        operation_id: string;
        branch: string;
        message: string;
        expected_fingerprint: string;
      },
    ) =>
      record<Commit>(
        await request(`/projects/${segment(project)}/commit`, input),
        "commit",
      ),
    commitStatus: async (project: string, operation: string) =>
      record<Commit>(
        await request(
          `/projects/${segment(project)}/commit/${segment(operation)}`,
        ),
        "commit",
      ),
    merge: async (
      project: string,
      input: {
        operation_id: string;
        ship_operation_id: string;
        gate_id: string;
        expected_head: string;
        auto: false;
        ready: boolean;
      },
    ) =>
      record<Merge>(
        await request(`/projects/${segment(project)}/merge`, input),
        "merge",
      ),
    mergeStatus: async (project: string, operation: string) =>
      record<Merge>(
        await request(
          `/projects/${segment(project)}/merge/${segment(operation)}`,
        ),
        "merge",
      ),
    mobileDevices: async (signal?: AbortSignal) =>
      object(await request("/mobile/devices", undefined, signal)) as unknown as MobileDevices,
    issueMobilePairing: async (input: { label: string; project_ids: string[] }, portfolioCeo = false) =>
      object(await request(portfolioCeo ? "/mobile/pairing/ceo" : "/mobile/pairing", input)) as unknown as MobilePairTicket,
    revokeMobileDevice: async (id: string) =>
      record<MobileDevice>(await request(`/mobile/devices/${segment(id)}/revoke`, {}), "device"),
    acpPermissions: async (signal?: AbortSignal) =>
      checked(z.object({ permissions: boundedArray(permissionSchema, 10_000) }), await request("/acp/permissions", undefined, signal)).permissions,
    decideAcpPermission: async (permission: AcpPermission, option_index: number | null, scope: DecisionScope = "once") =>
      request(`/chats/${segment(permission.chat_id)}/turns/${segment(permission.turn_id)}/permissions/${segment(permission.id)}`, scope === "once" ? { option_index } : { option_index, scope }),
    setPermissionMode: async (chat: string, mode: ApprovalMode) =>
      checked(z.object({ permissions: chatPermissionsSchema }), await request(`/chats/${segment(chat)}/permission-mode`, { mode })).permissions,
    runCommand: async (chat: string, input: { id: string; command: string }) =>
      record<CommandRecord>(await request(`/chats/${segment(chat)}/commands`, input), "command"),
    acpDoctor: async (signal?: AbortSignal) =>
      object(await request("/doctor", undefined, signal)) as unknown as AcpDoctorReport,
    accountQuotas: async (signal?: AbortSignal) =>
      list<AccountQuotaStatus>(await request("/dispatch/quotas", undefined, signal), "accounts"),
    portfolioProposals: async (signal?: AbortSignal) =>
      checked(z.object({ proposals: boundedArray(proposalSummarySchema, 128) }), await request("/portfolio/proposals", undefined, signal)).proposals,
    approveProposal: async (id: string) =>
      checked(z.object({ proposal: proposalAnswerSchema }), await request(`/portfolio/proposals/${segment(id)}/approve`, {})).proposal,
    declineProposal: async (id: string, note: string | null) =>
      checked(z.object({ proposal: proposalAnswerSchema }), await request(`/portfolio/proposals/${segment(id)}/decline`, note === null ? {} : { note })).proposal,
    reviseProposal: async (id: string, input: ReviseInput) =>
      checked(reviseReplySchema, await request(`/portfolio/proposals/${segment(id)}/revise`, reviseInputSchema.parse(input))).proposal,
    portfolioProposal: async (id: string) =>
      record<PortfolioProposal>(await request(`/portfolio/proposals/${segment(id)}`), "proposal"),
    portfolioPlans: async (signal?: AbortSignal) =>
      list<PortfolioPlan>(await request("/portfolio/plans", undefined, signal), "plans"),
    submitPortfolioPlan: async (input: PortfolioSpec) =>
      record<PortfolioPlan>(await request("/portfolio/plans", input), "plan"),
    stopPortfolioPlan: async (id: string) =>
      record<PortfolioPlan>(await request(`/portfolio/plans/${segment(id)}/stop`, {}), "plan"),
    tasks: async (signal?: AbortSignal) =>
      list<TaskRecord>(await request("/tasks", undefined, signal), "tasks"),
    taskSkills: async (project: string, signal?: AbortSignal) =>
      list<SkillSummary>(await request(`/projects/${segment(project)}/task-skills`, undefined, signal), "skills"),
    createTask: async (input: TaskRequest) =>
      record<TaskRecord>(await request("/tasks", input), "task"),
    taskAction: async (id: string, action: "cancel" | "cleanup") =>
      record<TaskRecord>(
        await request(`/tasks/${segment(id)}/${action}`, {}),
        "task",
      ),
    resumeTask: async (
      id: string,
      input: { instruction?: string; reset_repair_budget: boolean },
    ) =>
      record<TaskRecord>(
        await request(`/tasks/${segment(id)}/resume`, input),
        "task",
      ),
    submitWorkflow: (id: string, spec: unknown) =>
      request("/workflows", { id, spec }),
    projects: async (signal?: AbortSignal) =>
      list<Project>(await request("/projects", undefined, signal), "projects"),
    registerProject: async (project: Pick<Project, "id" | "name" | "cwd">) =>
      request("/projects", project),
    catalog: async (signal?: AbortSignal) =>
      object(
        await request("/catalog", undefined, signal),
      ) as unknown as Catalog,
    saveCatalog: async (catalog: Catalog) =>
      request("/catalog", {
        expected_revision: catalog.revision,
        document: catalog.document,
      }),
    route: async (
      cwd: string,
      selection: RouteSelection,
      required: string[] = [],
    ) =>
      object(
        await request("/route", {
          project_dir: cwd,
          selection,
          required_capabilities: required,
        }),
      ) as unknown as RouteDecision,
    files: async (id: string, prefix = "", signal?: AbortSignal) =>
      object(
        await request(
          `/projects/${segment(id)}/files?prefix=${segment(prefix)}`,
          undefined,
          signal,
        ),
      ) as unknown as { files: ProjectFile[]; truncated: boolean },
    file: async (id: string, path: string, signal?: AbortSignal) =>
      object(
        await request(
          `/projects/${segment(id)}/file?path=${segment(path)}`,
          undefined,
          signal,
        ),
      ) as unknown as FileContent,
    image: async (id: string, path: string, signal?: AbortSignal) => {
      const response = await fetch(`/v2/projects/${segment(id)}/image?path=${segment(path)}`, {
        signal, cache: "no-store", redirect: "error", headers: {"X-Goblins-Token": token},
      });
      if (!response.ok) throw new Error(`Image preview refused (${response.status}).`);
      const type = response.headers.get("content-type");
      const sha256 = response.headers.get("x-goblins-sha256") || "";
      const width = Number(response.headers.get("x-goblins-image-width"));
      const height = Number(response.headers.get("x-goblins-image-height"));
      if ((type !== "image/png" && type !== "image/jpeg") ||
          !/^[a-f0-9]{64}$/.test(sha256) ||
          !Number.isInteger(width) || !Number.isInteger(height) ||
          width < 1 || height < 1 || width > 8192 || height > 8192 || width*height > 32000000)
        throw new Error("Invalid raster preview metadata.");
      const blob = await response.blob();
      if (blob.size < 1 || blob.size > 8*1024*1024) throw new Error("Invalid raster preview size.");
      const digest = Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", await blob.arrayBuffer())), b=>b.toString(16).padStart(2,"0")).join("");
      if (digest !== sha256) throw new Error("Image preview content changed in transit.");
      return {blob, sha256, width, height};
    },
    changes: async (id: string, signal?: AbortSignal) =>
      object(
        await request(`/projects/${segment(id)}/changes`, undefined, signal),
      ) as unknown as Changes,
    context: async (id: string, signal?: AbortSignal) =>
      list<ContextEntry>(
        await request(`/projects/${segment(id)}/context`, undefined, signal),
        "entries",
      ),
    saveContext: async (
      id: string,
      entry: {
        id: string;
        title: string;
        body: string;
        expected_updated_at_ms?: number;
      },
    ) => request(`/projects/${segment(id)}/context`, entry),
    searchContext: async (id: string, query: string, signal?: AbortSignal) =>
      list<ContextEntry>(
        await request(
          `/context/search?project_id=${segment(id)}&q=${segment(query)}`,
          undefined,
          signal,
        ),
        "entries",
      ),
    orchestrationDiagnostics: async (signal?: AbortSignal) =>
      object(await request("/orchestration/diagnostics", undefined, signal)) as unknown as {
        enabled: boolean; hits: number; sqlite_reads: number; redis_errors: number; rejected_values: number; busy_fallbacks: number;
      },
    refreshSemanticIndex: async (id: string) =>
      object(await request(`/projects/${segment(id)}/repository-index/semantic`, {})) as unknown as {
        model: string; model_digest: string; dimension: number; chunks: number; head: string;
      },
    refreshRepositoryIndex: async (id: string) =>
      object(await request(`/projects/${segment(id)}/repository-index`, {})) as unknown as RepositorySnapshot,
    searchRepositoryIndex: async (id: string, q: string, signal?: AbortSignal) =>
      object(await request(`/projects/${segment(id)}/repository-index?q=${segment(q)}`, undefined, signal)) as unknown as RepositorySearch,
    clearRepositoryIndex: async (id: string) =>
      request(`/projects/${segment(id)}/repository-index/clear`, {}),
    gates: async (id: string, signal?: AbortSignal) =>
      list<Gate>(
        await request(`/projects/${segment(id)}/gates`, undefined, signal),
        "gates",
      ),
    runGate: async (
      id: string,
      gate: {
        id: string;
        argv: string[];
        resources?: ResourceRequest;
        priority?: number;
      },
    ) =>
      record<Gate>(
        await request(`/projects/${segment(id)}/gates`, gate),
        "gate",
      ),
    ship: async (
      id: string,
      input: {
        operation_id: string;
        gate_id: string;
        title: string;
        body: string;
        draft: true;
      },
    ) =>
      record<Ship>(
        await request(`/projects/${segment(id)}/ship`, input),
        "ship",
      ),
    shipStatus: async (id: string, operation: string) =>
      record<Ship>(
        await request(`/projects/${segment(id)}/ship/${segment(operation)}`),
        "ship",
      ),
    chats: async (signal?: AbortSignal) => {
      const chats = list<Chat>(await request("/chats", undefined, signal), "chats");
      checked(boundedArray(chatPermissionFields, 10_000), chats);
      return chats;
    },
    createChat: async (input: {
      id: string;
      title: string;
      project_id: string;
      selection: RouteSelection;
      sandbox?: { mode: "project_readonly" | "project_write" };
      execution_target?: ExecutionTarget;
      model?: string;
    }) => checkChatPermissions(record<Chat>(await request("/chats", input), "chat")),
    chat: async (id: string, signal?: AbortSignal) =>
      checkChatPermissions(record<Chat>(await request(`/chats/${segment(id)}`, undefined, signal), "chat")),
    sendTurn: async (id: string, turn: { id: string; text: string }) =>
      record<ChatTurn>(
        await request(`/chats/${segment(id)}/turns`, turn),
        "turn",
      ),
    steerTurn: async (chat: string, turn: string, input: {id: string; text: string}) =>
      record<SteeringOperation>(await request(`/chats/${segment(chat)}/turns/${segment(turn)}/steer`, input), "steer"),
    enqueueMessage: async (chat: string, input: {id: string; text: string; attachments?: readonly string[]}) =>
      record<QueuedMessage>(await request(`/chats/${segment(chat)}/queue`, input), "message"),
    uploadAttachment: async (chat: string, operation: string, file: Blob, name: string): Promise<StoredAttachment> => {
      if (!token) throw new Error("Open Home from the running Goblins controller.");
      const fileName = fileNameHeader(name);
      if (fileName === null) throw new Error("a file name cannot hold a control character");
      const response = await fetch(`/v2/chats/${segment(chat)}/attachments/${segment(operation)}`, {
        method: "POST", body: file, cache: "no-store", redirect: "error",
        headers: {"X-Goblins-Token":token,"Content-Type":"application/octet-stream","X-Goblins-File-Name":fileName},
      });
      const answer = await response.text();
      let value: unknown;
      try {
        value = JSON.parse(answer);
      } catch {
        throw new ApiError(response.ok ? "The controller returned an invalid response." : answer || `Request failed (${response.status}).`, response.status);
      }
      if (!response.ok) {
        const message = object(value).error;
        throw new ApiError(typeof message === "string" ? message : `Request failed (${response.status}).`, response.status);
      }
      return checked(attachmentSchema, object(value).attachment);
    },
    queueAction: async (chat: string, id: string, action: QueueAction) =>
      record<QueuedMessage>(await request(`/chats/${segment(chat)}/queue/${segment(id)}`, action), "message"),
    observeTurn: async (chat: string, turn: string, after: number, signal: AbortSignal,
      publish: (rows: ChatEvent[]) => void) => {
      if (!token) throw new Error("Open Home from the running Goblins controller.");
      await observeJournal(`/v2/chats/${segment(chat)}/turns/${segment(turn)}/agui`, token, chat, turn, after, signal, publish);
    },
    turnEvents: async (
      chat: string,
      turn: string,
      after = 0,
      signal?: AbortSignal,
    ) =>
      list<ChatEvent>(
        await request(
          `/chats/${segment(chat)}/turns/${segment(turn)}/events?after_seq=${after}&limit=500`,
          undefined,
          signal,
        ),
        "events",
      ),
    cancelTurn: async (chat: string, turn: string, operation: string) =>
      request(`/chats/${segment(chat)}/turns/${segment(turn)}/cancel`, {
        operation_id: operation,
      }),
    takeoverChat: async (chat: string, operation: string) =>
      record<ChatTakeover>(
        await request(`/chats/${segment(chat)}/takeover`, {
          operation_id: operation,
        }),
        "takeover",
      ),
    cancelTakeover: async (chat: string, takeover: string, operation: string) =>
      record<ChatTakeover>(
        await request(
          `/chats/${segment(chat)}/takeovers/${segment(takeover)}/cancel`,
          {
            operation_id: operation,
          },
        ),
        "takeover",
      ),
    mcpTools: async (project: string, server: string, signal?: AbortSignal) =>
      list<McpTool>(
        await request(
          `/mcp/servers/${segment(server)}/tools?project_id=${segment(project)}`,
          undefined,
          signal,
        ),
        "tools",
      ),
    callMcp: async (
      project: string,
      server: string,
      tool: string,
      operation: string,
      args: unknown,
      approved: boolean,
    ) =>
      object(
        await request(
          `/mcp/servers/${segment(server)}/tools/${segment(tool)}`,
          {
            project_id: project,
            operation_id: operation,
            arguments: args,
            approved,
          },
        ),
      ) as unknown as McpCall,
    ceo: async (signal?: AbortSignal) => {
      const result = object(await request("/portfolio/ceo", undefined, signal));
      return result.ceo === null ? null : record<CeoBinding>(result, "ceo");
    },
    ceoStatus: async (signal?: AbortSignal) => {
      const status = checked(ceoStatusSchema, await request("/portfolio/ceo", undefined, signal));
      return { ceo: status.ceo, wakeError: status.wake?.last_error ?? null };
    },
    setupCeo: async (project_id: string, profile_id: string) =>
      record<CeoBinding>(await request("/portfolio/ceo/setup", {project_id, profile_id}), "ceo"),
    startCeo: async (binding: CeoBinding) =>
      record<ChatTurn>(await request("/portfolio/ceo/start", binding), "turn"),
    bindCeo: async (binding: CeoBinding) => record<CeoBinding>(await request("/portfolio/ceo", binding), "ceo"),
    acpRegistry: async () => list<AcpListing>(await request("/acp/registry"), "agents"),
    questions: async (signal?: AbortSignal) =>
      checked(questionsSchema, await request("/questions", undefined, signal)).questions,
    answerQuestion: async (card: OwnerQuestion, answer: OwnerAnswer, attachments?: string[]) => {
      if (attachments?.length && !answerAttachments.safeParse(attachments).success)
        throw new Error("An answer takes up to eight uploaded attachments.");
      return request(`/projects/${segment(card.project_id)}/questions/${segment(card.id)}/answer`, attachments?.length ? { answer, attachments } : answer);
    },
    correctAnswer: (card: OwnerQuestion, revision: number, correction: string) =>
      request(`/projects/${segment(card.project_id)}/questions/${segment(card.id)}/answer`, { expected_revision: revision, correction }),
    approvals: async (signal?: AbortSignal) =>
      list<Approval>(
        await request("/approvals", undefined, signal),
        "approvals",
      ),
    decideApproval: async (approval: Approval, approve: boolean) =>
      object(
        await request(`/approvals/${segment(approval.operation_id)}/decide`, {
          project_id: approval.project_id,
          server_id: approval.server_id,
          approve,
        }),
      ) as unknown as McpCall,
    browserAction: async (
      project: string,
      profile: string,
      operation: string,
      action: "navigate" | "snapshot" | "screenshot",
      url: string | undefined,
      approved: boolean,
    ) =>
      object(
        await request(`/browser/${segment(profile)}/action`, {
          project_id: project,
          operation_id: operation,
          action,
          ...(url ? { url } : {}),
          approved,
        }),
      ) as unknown as McpCall,
    mcpOperations: async (project: string, signal?: AbortSignal) =>
      list<McpCall>(
        await request(
          `/mcp/operations?project_id=${segment(project)}`,
          undefined,
          signal,
        ),
        "operations",
      ),
    mcpOperation: async (project: string, server: string, operation: string) =>
      record<McpCall>(
        await request(
          `/mcp/servers/${segment(server)}/operations/${segment(operation)}?project_id=${segment(project)}`,
        ),
        "operation",
      ),
    terminalTicket: async (
      id: string,
      cols: number,
      rows: number,
      observe: boolean,
    ) =>
      object(
        await request(`/sessions/${segment(id)}/terminal/ticket`, {
          cols,
          rows,
          observe,
        }),
      ) as unknown as {
        ticket: string;
        protocol: "goblins-terminal";
        path: string;
        observe: boolean;
      },
  };
}
export type WorkspaceClient = ReturnType<typeof createWorkspaceClient>;

/** The data contract for Settings, Usage, Quests, Help and the composer's file mentions.
 *
 * Each schema below is one piece of data, and each client function names the
 * method and path that serves it. "Exists" means the engine serves it today.
 * "Proposed" means the screen is built against it and the engine does not
 * serve it yet: the request fails with 404 and the screen shows its one-line
 * empty state, never an invented figure.
 *
 * A field is optional only where a provider or host may not report it.
 * Every response is checked against its schema, and unknown fields are
 * dropped, so nothing outside this contract reaches the screens.
 * No response in this file may ever contain a secret value: a key or a secret
 * variable travels only in the body of the request that sets it. */
import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { createRequester } from "./client.ts";
import { agentName } from "./design-system/provider-identity.ts";
import { assignmentSchema, waitsForSchema } from "./overlap-api.ts";

const id = z.string().min(1);
const timestamp = z.number().int().nonnegative();
const currency = z.string().length(3);
const commit = z.string().regex(/^[0-9a-f]{7,64}$/);
const checkingTierSchema = z.enum(["mechanical", "standard", "deep", "critical"]);
export type CheckingTier = z.infer<typeof checkingTierSchema>;
/** An icon the engine serves itself: a path on this origin, never another site. */
const sameOriginIconOrNone = z.string().regex(/^\/(?!\/)/).optional().catch(undefined);

/* Updates. Proposed. One checker watches the app, each agent, each connector,
   the terminal service and the browser. */

const pendingUpdateSchema = z.object({
  kind: z.enum(["app", "agent", "connector", "terminal_service", "browser"]),
  /** The part's own identifier. An update is addressed by kind and id. */
  id,
  part: z.enum(["release", "adapter", "program", "packages"]).optional(),
  name: z.string().min(1),
  /** Optional: not every part has an icon. */
  icon_url: sameOriginIconOrNone,
  installed_version: z.string().min(1),
  available_version: z.string().min(1),
  /** One line on what changed. Empty when the publisher gave none. */
  summary: z.string(),
  /** ready: can be applied. applying: installing beside the current version. waiting: checked,
      switching at the next quiet moment. failed: rolled back. elsewhere: Goblins never applies
      it, and the reason says what does, such as an agent program its owner updates. */
  state: z.enum(["ready", "applying", "waiting", "failed", "elsewhere"]),
  /** Why it rolled back, or what applies it. Present when state is failed or elsewhere. */
  reason: z.string().min(1).optional(),
  is_restart_required: z.boolean(),
});
export type PendingUpdate = z.infer<typeof pendingUpdateSchema>;

const uncheckedPartSchema = pendingUpdateSchema.pick({ kind: true, id: true, name: true, part: true }).extend({
  installed_version: id.nullable(),
  reason: id,
});

export const updatesReportSchema = z.object({
  app_version: z.string().min(1),
  /** When the checker last finished. Null before its first run. */
  checked_at_ms: timestamp.nullable(),
  updates: boundedArray(pendingUpdateSchema, 1024),
  unchecked: boundedArray(uncheckedPartSchema, 4096).optional(),
  current: boundedArray(pendingUpdateSchema.pick({ kind: true, id: true, name: true, part: true }).extend({ version: id }), 4096).optional(),
});
export type UpdatesReport = z.infer<typeof updatesReportSchema>;

const updatePreferenceSchema = z.object({
  /** Agent and connector updates apply by themselves when idle. An app update always asks. */
  is_automatic: z.boolean(),
});
export type UpdatePreference = z.infer<typeof updatePreferenceSchema>;

const billingSchema = z.enum(["plan", "per_use"]);

const agentFailureSchema = z.object({ message: z.string() });

function withOwnerName<Agent extends { id: string; name: string }>(agent: Agent): Agent {
  return { ...agent, name: agentName(agent.id, agent.name) };
}

const pendingSignInSchema = z.object({ session_id: id, method_id: id, started_at_ms: timestamp });

export const installedAgentSchema = z.object({
  id,
  name: z.string().min(1),
  version: z.string().min(1),
  billing: billingSchema.optional(),
  state: z.enum(["installed", "needs_sign_in", "ready", "failed"]),
  reason: agentFailureSchema.nullable(),
  sign_in: pendingSignInSchema.nullable(),
}).transform(withOwnerName);
export type InstalledAgent = z.infer<typeof installedAgentSchema>;

export const availableAgentSchema = z.object({
  id,
  name: z.string().min(1),
  version: z.string().min(1),
  state: z.enum(["not_installed", "failed"]),
  installable: z.boolean(),
  unavailable_reason: z.string().min(1).nullable(),
  reason: agentFailureSchema.nullable(),
}).transform(withOwnerName);
export type AvailableAgent = z.infer<typeof availableAgentSchema>;

export const agentOverviewSchema = z.object({ agents: boundedArray(installedAgentSchema, 2048), available: boundedArray(availableAgentSchema, 2048) });
export type AgentOverview = z.infer<typeof agentOverviewSchema>;

const signInMethodSchema = z.object({ id, name: z.string().min(1), description: z.string().nullable(), kind: z.enum(["agent", "terminal"]) });
export type SignInMethod = z.infer<typeof signInMethodSchema>;

export const signInReplySchema = z
  .object({
    agent: z.object({ reason: agentFailureSchema.nullable() }),
    sign_in: z.discriminatedUnion("outcome", [
      z.object({ outcome: z.literal("signed_in") }),
      z.object({ outcome: z.literal("terminal_started"), session_id: id }),
      z.object({ outcome: z.literal("choose_method") }),
      z.object({ outcome: z.literal("not_signed_in") }),
    ]),
    methods: boundedArray(signInMethodSchema, 16),
  })
  .refine((reply) => reply.sign_in.outcome !== "choose_method" || reply.methods.length > 0);
export type SignInReply = z.infer<typeof signInReplySchema>;

function isHttpsAddress(text: string): boolean {
  try {
    const url = new URL(text);
    return url.protocol === "https:" && url.hostname !== "" && url.username === "" && url.password === "";
  } catch {
    return false;
  }
}

export const signInLinkSchema = z.object({ link: z.object({ url: z.string().refine(isHttpsAddress) }).nullable() });

const agentSignInStatusSchema = z.object({
  agent: z.object({ state: z.enum(["not_installed", "installed", "needs_sign_in", "ready", "failed"]), sign_in: pendingSignInSchema.nullable() }),
});
export type AgentSignInStatus = z.infer<typeof agentSignInStatusSchema>["agent"];

/* Accounts. Proposed. More than one account of a provider can be signed in. */

const allowanceSchema = z.object({
  kind: z.literal("allowance"),
  /** The window the provider meters, in its own words: "week", "5 hours". */
  window: z.string().min(1),
  /** 0 to 1. At 1 the limit is reached. */
  used_ratio: z.number().min(0),
  resets_at_ms: timestamp.optional(),
});
const spendSchema = z.object({
  kind: z.literal("spend"),
  currency,
  /** In whole units of the currency, as the provider reports it. */
  spent: z.number().min(0),
  cap: z.number().positive().optional(),
  resets_at_ms: timestamp.optional(),
});
export const accountSchema = z.object({
  id,
  agent_id: id,
  /** The provider's key, which also names its logo. */
  provider: id,
  provider_name: z.string().min(1),
  /** The email or key name the account reports. Optional: some report neither. */
  identity: z.string().min(1).optional(),
  billing: billingSchema,
  plan_name: z.string().min(1).optional(),
  state: z.enum(["signed_in", "signed_out"]),
  /** Use against the limit. Absent where the provider documents no way to read it. */
  usage: z.discriminatedUnion("kind", [allowanceSchema, spendSchema]).optional(),
});
export type Account = z.infer<typeof accountSchema>;

/* Models an agent reported for one account. Exists. Price and context size
   come from the cached public catalog, with its date. */

const choiceSchema = z.object({ id, name: z.string().min(1) });
export const agentModelsSchema = z.object({
  models: boundedArray(
    z.object({
      id,
      name: z.string().min(1),
      context_tokens: z.number().int().positive().optional(),
      /** Per million tokens, in the price list's currency. */
      input_price: z.number().min(0).optional(),
      output_price: z.number().min(0).optional(),
    }),
    24,
  ),
  modes: boundedArray(choiceSchema, 24),
  efforts: boundedArray(choiceSchema, 24),
  /** Absent when no model has a known price. */
  price_list: z.object({ source: z.string().min(1), dated_ms: timestamp, currency }).optional(),
});
export type AgentModels = z.infer<typeof agentModelsSchema>;

/* Provider keys. Proposed. The key itself is never returned. */

export const providerKeySchema = z.object({
  provider: id,
  provider_name: z.string().min(1),
  is_set: z.boolean(),
  /** The name the provider reports for the key. Optional: not every provider names keys. */
  name: z.string().min(1).optional(),
  used_for: boundedArray(z.string().min(1), 256),
  updated_at_ms: timestamp.optional(),
});
export type ProviderKey = z.infer<typeof providerKeySchema>;

/* The CEO's agent and model. Reading exists; choices and changing are proposed. */

export type CeoRunner = { chat_id: string; harness: string; model: string | null };

export const ceoChoiceSchema = z.object({
  id,
  name: z.string().min(1),
  /** Names the mark to draw. */
  harness: id,
  is_recommended: z.boolean(),
  is_current: z.boolean(),
});
export type CeoChoice = z.infer<typeof ceoChoiceSchema>;

/* Usage this month. Proposed. A figure is absent where no documented
   interface reports it, and the tile then says so. */

export const usageReportSchema = z.object({
  /** The calendar month, as YYYY-MM. */
  month: z.string().regex(/^\d{4}-(?:0[1-9]|1[0-2])$/),
  plans: boundedArray(
    z.object({
      account_id: id,
      provider: id,
      identity: z.string().min(1).optional(),
      window: z.string().min(1).optional(),
      used_ratio: z.number().min(0).optional(),
      limit: z.object({ message: z.string().min(1), reached_at_ms: timestamp }).optional(),
      resets_at_ms: timestamp.optional(),
    }),
    1024,
  ),
  keys: boundedArray(
    z.object({
      provider: id,
      name: z.string().min(1).optional(),
      currency: currency.optional(),
      spent: z.number().min(0).optional(),
      cap: z.number().positive().optional(),
    }),
    1024,
  ),
  /** Absent when the host reports no usage. */
  actions: z
    .object({
      currency: currency.optional(),
      /** Minutes the host's plan includes this month. */
      included_minutes: z.number().positive().optional(),
      repositories: boundedArray(z.object({ repository: z.string().min(1), minutes: z.number().min(0), cost: z.number().min(0).optional() }), 4096),
    })
    .optional(),
});
export type UsageReport = z.infer<typeof usageReportSchema>;


export const goblinContextSchema = z.object({
  chat_id: id,
  quest: z.string().min(1),
  goblin_name: z.string().min(1),
  persona: z.string().min(1),
  window_tokens: z.number().int().positive(),
  used_tokens: z.number().int().min(0),
  cost: z.object({ amount: z.number().min(0), currency }).optional(),
  /** The share at which the agent compacts. Optional: not every agent reports it. */
  compacts_at_ratio: z.number().min(0).max(1).optional(),
  parts: boundedArray(z.object({ kind: z.enum(["messages", "tools", "system", "skills", "memory"]), tokens: z.number().int().min(0) }), 5),
});
export type GoblinContext = z.infer<typeof goblinContextSchema>;

/* What Goblins holds on disk. Proposed. Work that has not landed is never regenerable. */

export const storageReportSchema = z.object({
  kinds: boundedArray(
    z.object({
      kind: z.enum(["worktrees", "build_caches", "package_stores", "agents", "logs", "history"]),
      bytes: z.number().int().min(0),
      is_regenerable: z.boolean(),
      regenerable_bytes: z.number().int().min(0).optional(),
    }),
    7,
  ),
  regenerable_limit_bytes: z.number().int().positive(),
  measured_at_ms: timestamp,
  reclaimable_bytes: z.number().int().min(0).optional(),
  disk: z
    .object({
      free_bytes: z.number().int().min(0).nullable(),
      floor_bytes: z.number().int().min(0),
      level: z.enum(["ok", "warn", "hold", "unknown"]),
    })
    .optional(),
  held: boundedArray(z.object({ what: z.string().min(1), why: z.string().min(1) }), 64).optional(),
});
export type StorageReport = z.infer<typeof storageReportSchema>;

const bytes = z.number().int().min(0);

export const ARCHIVE_KINDS = ["chat", "turns"] as const;
export type ArchiveKind = (typeof ARCHIVE_KINDS)[number];
const archiveMonth = z.string().regex(/^\d{4}-(?:0[1-9]|1[0-2])$/);

export const archivedUnitSchema = z.object({
  kind: z.enum(ARCHIVE_KINDS),
  id,
  project_id: z.string(),
  settled_at_ms: timestamp,
  month: archiveMonth,
  bytes,
  chat_id: id.optional(),
});
export type ArchivedUnit = z.infer<typeof archivedUnitSchema>;

export const archivedPageSchema = z.object({ units: boundedArray(archivedUnitSchema, 100), next: z.string().min(1).nullable() });
export type ArchivedPage = z.infer<typeof archivedPageSchema>;

const archivedTurnSchema = z.object({
  id,
  state: z.string().min(1),
  text: z.string().optional(),
  error: z.string().nullish(),
  created_at_ms: timestamp.optional(),
  updated_at_ms: timestamp.optional(),
});
export type ArchivedTurn = z.infer<typeof archivedTurnSchema>;

const archivedRecordSchema = z
  .object({
    name: z.string().nullish(),
    spec: z.object({ title: z.string().nullish(), kind: z.string().nullish(), model: z.string().nullish() }).nullish(),
    chat_id: z.string().nullish(),
  })
  .catch({});

const archivedReplySchema = z.object({
  turn_id: id,
  messages: boundedArray(z.string(), 4096),
  cut: z.string().min(1).optional(),
});
export type ArchivedReply = z.infer<typeof archivedReplySchema>;

export const archivedSchema = z.object({
  archived: archivedUnitSchema,
  record: archivedRecordSchema,
  turns: boundedArray(archivedTurnSchema.nullable().catch(null), 10_000).transform((turns) => turns.filter((turn): turn is ArchivedTurn => turn !== null)),
  replies: boundedArray(archivedReplySchema.nullable().catch(null), 10_000)
    .default([])
    .transform((replies) => replies.filter((reply): reply is ArchivedReply => reply !== null)),
});
export type Archived = z.infer<typeof archivedSchema>;

export const archiveDeletedSchema = z.object({ through_month: archiveMonth, months: boundedArray(archiveMonth, 1200), units: z.number().int().min(0) });
export type ArchiveDeleted = z.infer<typeof archiveDeletedSchema>;

const fullPath = z.string().regex(/^\//);

export const backupTakenSchema = z.object({
  operation_id: id,
  backup: fullPath,
  state_dir: fullPath,
  bytes,
  files: boundedArray(z.object({ path: z.string().min(1), bytes }), 10_000),
  created_at_ms: timestamp,
  left_out: boundedArray(z.string().min(1), 1024),
});
export type BackupTaken = z.infer<typeof backupTakenSchema>;

export const uninstallPlanSchema = z.object({
  state_dir: fullPath,
  install_dir: fullPath.nullable(),
  remove_data: z.boolean(),
  removes: boundedArray(z.object({ path: fullPath, what: z.string().min(1) }), 10_000),
  keeps: boundedArray(z.object({ path: fullPath, why: z.string().min(1) }), 10_000),
  notes: boundedArray(z.string().min(1), 1024),
});
export type UninstallPlan = z.infer<typeof uninstallPlanSchema>;

export const doctorReportSchema = z.object({
  version: z.string().min(1),
  platform: z.string().min(1),
  architecture: z.string().min(1),
  runtime: z.object({ name: z.string().min(1), required_version: z.string().min(1) }),
  resources: z.object({
    snapshot: z.object({
      total_memory_bytes: bytes.nullish(),
      available_memory_bytes: bytes.nullish(),
      disk_available_bytes: bytes.nullish(),
    }),
    policy: z.object({ disk_floor_bytes: bytes.nullish() }).nullish(),
    budget: z.object({ memory_available_for_jobs_bytes: bytes.nullish() }).nullish(),
    enforcement: z.object({ available: z.boolean(), backend: z.string().nullish(), reason: z.string().nullish() }),
  }),
  dictation: z.object({ configuration_ready: z.boolean() }),
  harnesses: boundedArray(
    z.object({
      project_id: id,
      routing: z.object({ selected_profile_id: z.string().nullish() }).nullish(),
      error: z.string().nullish(),
      acp_error: z.string().nullish(),
    }),
    4096,
  ),
});
export type DoctorReport = z.infer<typeof doctorReportSchema>;

/* Environment variables. Proposed. A scope returns only its own variables;
   the screen lays a project's over the ones for all projects.
   No response may ever contain a secret value: a secret has no value field,
   and one sent by mistake is dropped here. */

const variableFields = {
  name: z.string().regex(/^[A-Za-z_][A-Za-z0-9_]{0,127}$/),
  updated_at_ms: timestamp,
  /** The agents it is limited to. Empty: every agent working in the scope. */
  agent_ids: boundedArray(id, 64),
};
const environmentVariableSchema = z.discriminatedUnion("is_secret", [
  z.object({ ...variableFields, is_secret: z.literal(true) }),
  z.object({ ...variableFields, is_secret: z.literal(false), value: z.string() }),
]);
export type EnvironmentVariable = z.infer<typeof environmentVariableSchema>;

/** A variable as a scope shows it: null when the scope sets it itself. */
export type ScopedVariable = EnvironmentVariable & { inherited_from: "all_projects" | null };

export const environmentSchema = z.object({
  variables: boundedArray(environmentVariableSchema, 4096),
  /** Variables a running quest is waiting for, asked through a step card. */
  requests: boundedArray(z.object({ name: variableFields.name, quest: z.string().min(1), card_id: id }), 16),
});
export type Environment = z.infer<typeof environmentSchema>;
export type EnvironmentRequest = Environment["requests"][number];

export type EnvironmentScope = { kind: "all_projects" } | { kind: "project"; project_id: string };

/** Omit value to keep the stored one. The engine refuses a plain value under a sensitive name. */
export type VariableWrite = { is_secret: boolean; value?: string; agent_ids: readonly string[] };

const checkFields = {
  id,
  name: z.string().min(1),
  summary: z.string().min(1).optional(),
  ran_by: z.discriminatedUnion("kind", [z.object({ kind: z.literal("engine") }), z.object({ kind: z.literal("goblin"), step_id: id })]),
};
const questCheckSchema = z.discriminatedUnion("result", [
  z.object({
    ...checkFields,
    result: z.enum(["passed", "failed"]),
    commit: commit.optional(),
    evidence: z.object({
      receipt_id: id,
      command: boundedArray(z.string(), 4096, 1).optional(),
      output: z.string().optional(),
      findings: boundedArray(z.string().min(1), 4096),
      decisions_needed: boundedArray(z.object({ kind: z.enum(["rules_file", "fixed_file"]), path: z.string().min(1), sha256: z.string().regex(/^[0-9a-f]{64}$/) }), 4096).optional(),
      attachments: boundedArray(z.object({ name: z.string().min(1), sha256: z.string().regex(/^[0-9a-f]{64}$/), is_picture: z.boolean().optional() }), 8).optional(),
    }),
  }),
  z.object({ ...checkFields, result: z.literal("not_run") }),
]);
export type QuestCheck = z.infer<typeof questCheckSchema>;

export const questChecksSchema = z
  .object({
    tier: checkingTierSchema.nullable(),
    tier_note: z.string().min(1).optional(),
    skipped: boundedArray(z.object({ stage: z.string().min(1), reason: z.string().min(1) }), 48).optional(),
    stages: boundedArray(
      z.object({
        step_id: id,
        kind: z.enum(["plan", "implement", "verify", "repair", "review", "product_test", "security_review", "adversarial_test"]),
        depends_on: boundedArray(id, 48),
        checks: boundedArray(questCheckSchema, 128),
      }),
      48,
    ),
  })
  .refine(({ stages }) =>
    stages.every(
      (stage, index) =>
        stages.findIndex((other) => other.step_id === stage.step_id) === index &&
        stage.depends_on.every((dependency) => stages.slice(0, index).some((earlier) => earlier.step_id === dependency)),
    ),
  );
export type QuestChecks = z.infer<typeof questChecksSchema>;

export const projectRuleSchema = z.object({
  id,
  name: z.string().min(1),
  count: z.number().int().min(0),
  previous_count: z.number().int().min(0).nullable(),
});
export type ProjectRule = z.infer<typeof projectRuleSchema>;

/* Served today. */

export const playbookSchema = z.object({
  id,
  title: z.string().min(1),
  when_to_use: z.string(),
  default_tier: checkingTierSchema,
  rules: boundedArray(z.string(), 24),
  stages: boundedArray(
    z.object({
      id,
      title: z.string().min(1),
      role: z.enum(["plan", "implement", "verify", "repair", "review"]),
      connectors: boundedArray(z.object({ id, is_optional: z.boolean(), fallback: z.string() }), 512),
    }),
    48,
  ),
});
export type Playbook = z.infer<typeof playbookSchema>;

export const connectorSchema = z.object({
  id,
  label: z.string().min(1),
  enabled: z.boolean().default(false),
  allowed_tools: boundedArray(z.string(), 256).default([]),
});
export type Connector = z.infer<typeof connectorSchema>;

export const projectSchema = z.object({ id, name: z.string().min(1) });
export type ProjectRef = z.infer<typeof projectSchema>;

export const projectFilesSchema = z.object({ files: boundedArray(z.object({ path: z.string().min(1), kind: z.literal("file") }), 10_000), truncated: z.boolean() });
export type ProjectFileList = { paths: readonly string[]; isTruncated: boolean };

export const gateReceiptSchema = z.object({
  id,
  status: z.enum(["dispatching", "queued", "running", "passed", "failed", "stale", "cancelling", "cancelled", "uncertain"]),
  command: boundedArray(z.string(), 4096, 1),
  head: commit.nullable(),
  verified_fingerprint: z.string().min(1).nullable(),
  environment_digest: z.string().min(1),
  error: z.string().nullable(),
});
export type GateReceipt = z.infer<typeof gateReceiptSchema>;

export const questPlanSchema = z.object({
  id,
  runs: boundedArray(
    z.object({
      nodes: boundedArray(
        z.object({
          id,
          task_id: id,
          project_id: id,
          title: z.string().min(1),
          phase: z.enum(["pending", "dispatching", "linked", "uncertain", "stopped"]),
          reason: z.string().min(1).nullable(),
          assignment: assignmentSchema.nullish(),
          waits_for: waitsForSchema.nullish(),
        }),
        32,
      ),
    }),
    16,
  ),
});
export type QuestPlan = z.infer<typeof questPlanSchema>;

export const awaySwitchSchema = z.discriminatedUnion("state", [
  z.object({ state: z.literal("off") }),
  z.object({ state: z.literal("on") }),
  z.object({ state: z.literal("turning_off") }),
  z.object({ state: z.literal("unreadable") }),
]);
export type AwaySwitch = z.infer<typeof awaySwitchSchema>;

export const awayStatusSchema = z.object({ switch: awaySwitchSchema, last_report: id.nullable() });
export type AwayStatus = z.infer<typeof awayStatusSchema>;

const awayMergeSchema = z.enum(["pending", "requested", "merged", "uncertain", "head_changed"]);
export type AwayMerge = z.infer<typeof awayMergeSchema>;

const awayTaskSchema = z.object({
  task_id: id,
  title: z.string(),
  project_id: id,
  state: z.string().min(1),
  merge: awayMergeSchema.nullable().optional(),
  goblin: z.string().min(1).nullable().optional(),
});
export type AwayTask = z.infer<typeof awayTaskSchema>;

const awayDecisionSchema = z.object({
  seq: z.number().int().positive(),
  changed_to: z.string().min(1).nullable().optional(),
  record: z.object({
    outcome: z.literal("decided"),
    question: z.string().min(1),
    options: boundedArray(z.string(), 12),
    decided: z.string().min(1),
    evidence: z.string(),
    subject: z.object({ kind: z.enum(["choice", "goblin_question", "proposal", "landing"]) }),
    task_id: id.nullable(),
  }),
});
export type AwayDecision = z.infer<typeof awayDecisionSchema>;

const AWAY_ACT_KINDS: readonly string[] = ["answered_question", "resolved_proposal", "revised_proposal", "delivery", "answered_permission", "decided_connector_call", "message_to_ceo"];
const knownAwayActSchema = z.discriminatedUnion("kind", [
  z.object({ at_ms: timestamp, kind: z.literal("answered_question"), project_id: id }),
  z.object({ at_ms: timestamp, kind: z.literal("resolved_proposal"), decision: z.enum(["approved", "declined"]) }),
  z.object({ at_ms: timestamp, kind: z.literal("revised_proposal") }),
  z.object({ at_ms: timestamp, kind: z.literal("delivery"), operation: z.string().min(1), project_id: id }),
  z.object({ at_ms: timestamp, kind: z.literal("answered_permission"), chat_id: id, option_index: z.number().int().nonnegative().nullable().optional() }),
  z.object({ at_ms: timestamp, kind: z.literal("decided_connector_call"), project_id: id, server_id: id, approved: z.boolean() }),
  z.object({ at_ms: timestamp, kind: z.literal("message_to_ceo"), chat_id: id, text: z.string() }),
]);
const awayActSchema = z.union([
  knownAwayActSchema,
  z.object({ kind: z.string().refine((kind) => !AWAY_ACT_KINDS.includes(kind)) }).transform(() => ({ kind: "unknown" as const })),
]);
export type AwayAct = z.infer<typeof awayActSchema>;

const ownersReasonSchema = z.enum(["credentials", "sign_in", "spend_refused", "updating_goblins", "tool_refused", "deletes_data_without_verified_backup"]);
export type OwnersReason = z.infer<typeof ownersReasonSchema>;

const awayNeedSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("question"), project_id: id, question_id: id, prompt: z.string().min(1) }),
  z.object({ kind: z.literal("proposal"), proposal_id: id, title: z.string().min(1) }),
  z.object({ kind: z.literal("step"), seq: z.number().int().positive(), what: z.string().min(1), why: ownersReasonSchema }),
  z.object({ kind: z.literal("landing"), task_id: id, title: z.string(), project_id: id }),
  z.object({ kind: z.literal("permission"), chat_id: id, request_id: id, title: z.string().min(1) }),
  z.object({ kind: z.literal("connector_approval"), project_id: id, server_id: id, operation_id: id, tool: z.string().min(1) }),
  z.object({ kind: z.literal("merge_train"), entry_id: id, task_id: id, project_id: id, title: z.string(), state: z.enum(["uncertain", "awaiting_owner", "failed", "removed"]), reason: z.string().nullable() }),
]);
export type AwayNeed = z.infer<typeof awayNeedSchema>;

export const awayReportSchema = z.object({
  stretch: z.object({ id, since_ms: timestamp }),
  ending: z.object({ ended_at_ms: timestamp }),
  is_reset: z.boolean(),
  finished: boundedArray(awayTaskSchema, 10_000),
  decided_for_owner: boundedArray(awayDecisionSchema, 500),
  decided_for_goblins: boundedArray(awayDecisionSchema, 500),
  done_through_owner_api: boundedArray(awayActSchema, 500),
  needs_owner: boundedArray(awayNeedSchema, 10_000),
  under_way: boundedArray(awayTaskSchema, 10_000),
  notes: boundedArray(z.string().min(1), 1024),
  shows_withheld: z.number().int().nonnegative().optional(),
});
export type AwayReport = z.infer<typeof awayReportSchema>;

export const awayChangeSchema = z.object({ decision_seq: z.number().int().positive(), text: z.string().min(1) });
export type AwayChange = z.infer<typeof awayChangeSchema>;

function parse<Output>(schema: z.ZodType<Output, z.ZodTypeDef, unknown>, value: unknown): Output {
  const result = schema.safeParse(value);
  // The payload is left out of the message: it is not known to be free of secrets.
  if (!result.success) throw new Error("The controller returned a response this screen does not understand.");
  return result.data;
}

const segment = encodeURIComponent;

function environmentPath(scope: EnvironmentScope): string {
  return scope.kind === "project" ? `/projects/${segment(scope.project_id)}/environment` : "/environment";
}

async function desktopOffer(report: UpdatesReport): Promise<UpdatesReport> {
  const desktop = typeof window === "undefined" ? undefined : window.__TAURI_INTERNALS__;
  if (!desktop) return report;
  const previous = report.updates.find((item) => item.kind === "app");
  const unchecked = report.unchecked?.filter((item) => item.kind !== "app") ?? [];
  let version: string | null;
  try {
    version = id.nullable().parse(await desktop.invoke("check_app_update"));
  } catch {
    if (!previous) unchecked.push({ kind: "app", id: "goblins", part: "release", name: "Goblins", installed_version: report.app_version, reason: "Could not check for a signed release" });
    return { ...report, unchecked };
  }
  if (!version || previous?.available_version === version) return { ...report, unchecked };
  const offer: PendingUpdate = {
    kind: "app", id: "goblins", part: "release", name: "Goblins",
    installed_version: report.app_version, available_version: version,
    summary: "", state: "ready", is_restart_required: true,
  };
  return { ...report, unchecked, updates: [offer, ...report.updates.filter((item) => item.kind !== "app")] };
}

export function createSettingsClient(token: string) {
  const request = createRequester(token);
  const read = async <Output>(schema: z.ZodType<Output, z.ZodTypeDef, unknown>, path: string, signal?: AbortSignal) =>
    parse(schema, await request(path, undefined, signal));
  const write = async <Output>(schema: z.ZodType<Output, z.ZodTypeDef, unknown>, path: string, body: unknown) => parse(schema, await request(path, body));
  const projectFileList = async (projectId: string, signal?: AbortSignal): Promise<ProjectFileList> => {
    const list = await read(projectFilesSchema, `/projects/${segment(projectId)}/files`, signal);
    return { paths: list.files.map((file) => file.path), isTruncated: list.truncated };
  };

  return {
    /** Proposed. GET /v2/updates */
    updates: (signal?: AbortSignal) => read(updatesReportSchema, "/updates", signal).then(desktopOffer),
    /** Proposed. POST /v2/updates/{kind}/{id}/apply {operation_id} */
    applyUpdate: async (update: PendingUpdate, operation_id: string) => {
      if (update.kind === "app" && typeof window !== "undefined" && window.__TAURI_INTERNALS__) {
        await window.__TAURI_INTERNALS__.invoke("install_app_update", { version: update.available_version });
        return { ...update, state: "applying" as const };
      }
      return (await write(z.object({ update: pendingUpdateSchema }), `/updates/${segment(update.kind)}/${segment(update.id)}/apply`, { operation_id, available_version: update.available_version })).update;
    },
    /** Proposed. POST /v2/updates/apply {operation_id} */
    applyAllUpdates: (operation_id: string, offers: PendingUpdate[]) =>
      write(updatesReportSchema, "/updates/apply", {
        operation_id,
        offers: offers.filter((item) => item.kind !== "app").map(({ kind, id, available_version }) => ({ kind, id, available_version })),
      }).then(desktopOffer),
    /** Proposed. GET /v2/updates/preference */
    updatePreference: (signal?: AbortSignal) => read(updatePreferenceSchema, "/updates/preference", signal),
    /** Proposed. POST /v2/updates/preference {is_automatic} */
    setUpdatePreference: (is_automatic: boolean) => write(updatePreferenceSchema, "/updates/preference", { is_automatic }),

    agents: (signal?: AbortSignal) => read(agentOverviewSchema, "/agents", signal),
    installAgent: async (agentId: string, operation_id: string) => {
      await request(`/agents/${segment(agentId)}/install`, { operation_id });
    },
    signInAgent: (agentId: string, operation_id: string, method_id?: string) =>
      write(signInReplySchema, `/agents/${segment(agentId)}/sign-in`, { operation_id, ...(method_id === undefined ? {} : { method_id }) }),
    signInLink: async (agentId: string, signal?: AbortSignal) => (await read(signInLinkSchema, `/agents/${segment(agentId)}/sign-in-link`, signal)).link,
    agentSignInStatus: async (agentId: string, signal?: AbortSignal) => (await read(agentSignInStatusSchema, `/agents/${segment(agentId)}`, signal)).agent,

    /** Proposed. GET /v2/accounts */
    accounts: async (signal?: AbortSignal) => (await read(z.object({ accounts: boundedArray(accountSchema, 1024) }), "/accounts", signal)).accounts,
    /** Exists. GET /v2/agents/{agent}/accounts/{account}/models */
    agentModels: (agentId: string, accountId: string, signal?: AbortSignal) =>
      read(agentModelsSchema, `/agents/${segment(agentId)}/accounts/${segment(accountId)}/models`, signal),

    /** Proposed. GET /v2/keys */
    keys: async (signal?: AbortSignal) => (await read(z.object({ keys: boundedArray(providerKeySchema, 1024) }), "/keys", signal)).keys,
    /** Proposed. POST /v2/keys/{provider} {secret}. The secret travels only in this body. */
    saveKey: async (provider: string, secret: string) => (await write(z.object({ key: providerKeySchema }), `/keys/${segment(provider)}`, { secret })).key,
    /** Proposed. POST /v2/keys/{provider}/remove {} */
    removeKey: async (provider: string) => (await write(z.object({ key: providerKeySchema }), `/keys/${segment(provider)}/remove`, {})).key,

    /** Exists. GET /v2/portfolio/ceo, then GET /v2/chats/{id}. Null before setup. */
    ceoRunner: async (signal?: AbortSignal): Promise<CeoRunner | null> => {
      const binding = (await read(z.object({ ceo: z.object({ chat_id: id }).nullable() }), "/portfolio/ceo", signal)).ceo;
      if (!binding) return null;
      const chat = (await read(z.object({ chat: z.object({ kind: id, model: z.string().nullish() }) }), `/chats/${segment(binding.chat_id)}`, signal)).chat;
      return { chat_id: binding.chat_id, harness: chat.kind, model: chat.model ?? null };
    },
    /** Proposed. GET /v2/portfolio/ceo/choices */
    ceoChoices: async (signal?: AbortSignal) => (await read(z.object({ choices: boundedArray(ceoChoiceSchema, 4096) }), "/portfolio/ceo/choices", signal)).choices,
    /** Proposed. POST /v2/portfolio/ceo/runner {choice_id, operation_id} */
    setCeoRunner: async (choice_id: string, operation_id: string) =>
      (await write(z.object({ choices: boundedArray(ceoChoiceSchema, 4096) }), "/portfolio/ceo/runner", { choice_id, operation_id })).choices,

    /** Proposed. GET /v2/usage?month=YYYY-MM */
    usage: (month: string, signal?: AbortSignal) => read(usageReportSchema, `/usage?month=${segment(month)}`, signal),
    /** Proposed. GET /v2/usage/contexts */
    goblinContexts: async (signal?: AbortSignal) => (await read(z.object({ contexts: boundedArray(goblinContextSchema, 4096) }), "/usage/contexts", signal)).contexts,
    /** Proposed. POST /v2/chats/{id}/compact {operation_id} */
    compactContext: async (chatId: string, operation_id: string) =>
      (await write(z.object({ context: goblinContextSchema }), `/chats/${segment(chatId)}/compact`, { operation_id })).context,

    /** Exists. GET /v2/storage */
    storage: (signal?: AbortSignal) => read(storageReportSchema, "/storage", signal),
    /** Exists. POST /v2/storage/limit {regenerable_limit_bytes} */
    setStorageLimit: (regenerable_limit_bytes: number) => write(storageReportSchema, "/storage/limit", { regenerable_limit_bytes }),
    /** Exists. POST /v2/storage/clear {operation_id}. Clears regenerable data only. */
    clearStorage: (operation_id: string) => write(storageReportSchema, "/storage/clear", { operation_id }),
    archivedPage: (kind: ArchiveKind, before: string | null, signal?: AbortSignal) =>
      read(archivedPageSchema, `/storage/archive/${segment(kind)}${before === null ? "" : `?before=${segment(before)}`}`, signal),
    archived: (kind: ArchiveKind, archivedId: string, signal?: AbortSignal) => read(archivedSchema, `/storage/archive/${segment(kind)}/${segment(archivedId)}`, signal),
    deleteArchive: (operation_id: string, through_month: string) => write(archiveDeletedSchema, "/storage/archive/delete", { operation_id, through_month }),
    backUp: (operation_id: string, path: string) => write(backupTakenSchema, "/storage/backup", { operation_id, path }),
    uninstallPlan: (removeData: boolean, signal?: AbortSignal) => read(uninstallPlanSchema, `/storage/uninstall-plan${removeData ? "?remove_data=true" : ""}`, signal),

    /** Exists. GET /v2/doctor */
    doctor: (signal?: AbortSignal) => read(doctorReportSchema, "/doctor", signal),

    /** Proposed. GET /v2/environment, or GET /v2/projects/{id}/environment */
    environment: (scope: EnvironmentScope, signal?: AbortSignal) => read(environmentSchema, environmentPath(scope), signal),
    /** Proposed. POST {scope path}/{name} {is_secret, value?, agent_ids}. A secret value travels only in this body. */
    setVariable: async (scope: EnvironmentScope, name: string, variable: VariableWrite) =>
      (await write(z.object({ variable: environmentVariableSchema }), `${environmentPath(scope)}/${segment(name)}`, variable)).variable,
    /** Proposed. POST {scope path}/{name}/remove {} */
    removeVariable: async (scope: EnvironmentScope, name: string) => {
      await request(`${environmentPath(scope)}/${segment(name)}/remove`, {});
    },

    questChecks: (taskId: string, signal?: AbortSignal) => read(questChecksSchema, `/tasks/${segment(taskId)}/checks`, signal),
    projectRules: async (projectId: string, signal?: AbortSignal) =>
      (await read(z.object({ rules: boundedArray(projectRuleSchema, 64) }), `/projects/${segment(projectId)}/rules`, signal)).rules,
    questPlans: async (signal?: AbortSignal) => (await read(z.object({ plans: boundedArray(questPlanSchema, 128) }), "/portfolio/plans", signal)).plans,
    gateReceipt: async (projectId: string, gateId: string, signal?: AbortSignal) =>
      (await read(z.object({ gate: gateReceiptSchema }), `/projects/${segment(projectId)}/gates/${segment(gateId)}`, signal)).gate,

    /** Exists. GET /v2/playbooks */
    playbooks: async (signal?: AbortSignal) => (await read(z.object({ playbooks: boundedArray(playbookSchema, 256) }), "/playbooks", signal)).playbooks,
    /** Exists. GET /v2/catalog, the mcp_servers of its document. */
    connectors: async (signal?: AbortSignal) =>
      (await read(z.object({ document: z.object({ mcp_servers: boundedArray(connectorSchema, 512) }) }), "/catalog", signal)).document.mcp_servers,
    /** Exists. GET /v2/projects */
    projects: async (signal?: AbortSignal) => (await read(z.object({ projects: boundedArray(projectSchema, 4096) }), "/projects", signal)).projects,
    projectFiles: async (projectId: string, signal?: AbortSignal) => (await projectFileList(projectId, signal)).paths,
    projectFileList,

    away: (signal?: AbortSignal) => read(awayStatusSchema, "/away", signal),
    turnAwayOn: async () => (await write(z.object({ away: awaySwitchSchema }), "/away/on", {})).away,
    turnAwayOff: async () => (await write(z.object({ away: awaySwitchSchema }), "/away/off", {})).away,
    awayReport: async (stretchId: string, signal?: AbortSignal) =>
      (await read(z.object({ report: awayReportSchema }), `/away/report?stretch_id=${segment(stretchId)}`, signal)).report,
    changeAwayDecision: async (seq: number, text: string) => (await write(z.object({ change: awayChangeSchema }), `/away/decisions/${seq}/change`, { text })).change,
  };
}
export type SettingsClient = ReturnType<typeof createSettingsClient>;

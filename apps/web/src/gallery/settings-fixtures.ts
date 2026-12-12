import type {
  Account,
  AgentModels,
  Archived,
  ArchivedUnit,
  BackupTaken,
  AgentOverview,
  AvailableAgent,
  CeoChoice,
  CeoRunner,
  Connector,
  DoctorReport,
  Environment,
  GoblinContext,
  InstalledAgent,
  PendingUpdate,
  Playbook,
  ProjectRef,
  ProviderKey,
  SignInMethod,
  StorageReport,
  UninstallPlan,
  UpdatesReport,
  UsageReport,
} from "../settings-api";
import type { ArchiveListing } from "../ui/archive-rules";

const HOUR_MS = 3_600_000;

/** Tuesday 8 December 2026. Every fixture time is midday UTC, so a day reads the same in any time zone. */
export const FIXTURE_NOW = Date.UTC(2026, 11, 8, 12);
const THURSDAY = Date.UTC(2026, 11, 10, 12);
const NEXT_WEEK = Date.UTC(2026, 11, 18, 12);

export const APP_UPDATE: PendingUpdate = {
  kind: "app",
  id: "goblins",
  name: "Goblins",
  installed_version: "2.0.0",
  available_version: "2.0.1",
  summary: "faster tile resize",
  state: "ready",
  is_restart_required: true,
};

export const AGENT_UPDATE: PendingUpdate = {
  kind: "agent",
  id: "codex",
  name: "Codex",
  installed_version: "0.147.0",
  available_version: "0.148.0",
  summary: "resume survives compaction",
  state: "ready",
  is_restart_required: false,
};

const CONNECTOR_UPDATE: PendingUpdate = {
  kind: "connector",
  id: "github",
  name: "GitHub",
  installed_version: "1.3.2",
  available_version: "1.4.0",
  summary: "adds review comments",
  state: "ready",
  is_restart_required: false,
};

const TERMINAL_UPDATE: PendingUpdate = {
  kind: "terminal_service",
  id: "herdr-core",
  name: "Herdr Core",
  installed_version: "0.1.23",
  available_version: "0.1.24",
  summary: "quieter reconnects",
  state: "waiting",
  is_restart_required: false,
};

const BROWSER_UPDATE: PendingUpdate = {
  kind: "browser",
  id: "chromium",
  name: "Chromium",
  installed_version: "131.0",
  available_version: "132.0",
  summary: "security fixes",
  state: "failed",
  reason: "its check opened no page in 30 seconds",
  is_restart_required: false,
};

export const UPDATES_NONE: UpdatesReport = { app_version: "2.0.0", checked_at_ms: FIXTURE_NOW - 2 * HOUR_MS, updates: [] };
export const UPDATES_ONE: UpdatesReport = { ...UPDATES_NONE, updates: [APP_UPDATE] };
export const UPDATES_TWO: UpdatesReport = { ...UPDATES_NONE, updates: [AGENT_UPDATE, APP_UPDATE] };
/** Out of order on purpose: the screen puts the app first, then agents. */
export const UPDATES_SEVERAL: UpdatesReport = { ...UPDATES_NONE, updates: [CONNECTOR_UPDATE, AGENT_UPDATE, APP_UPDATE] };
export const UPDATES_IN_FLIGHT: UpdatesReport = {
  ...UPDATES_NONE,
  updates: [{ ...AGENT_UPDATE, state: "applying" }, TERMINAL_UPDATE, BROWSER_UPDATE],
};

export const PROGRAM_UPDATE: PendingUpdate = {
  kind: "agent",
  id: "codex",
  part: "program",
  name: "Codex CLI",
  installed_version: "0.172.0",
  available_version: "0.177.1",
  summary: "",
  state: "elsewhere",
  reason: "Goblins does not run this program's own update yet; it updates with: codex update",
  is_restart_required: false,
};

export const UPDATES_WITH_PROGRAM: UpdatesReport = {
  ...UPDATES_NONE,
  updates: [PROGRAM_UPDATE, { ...AGENT_UPDATE, part: "adapter" }],
};

export const AGENTS: readonly InstalledAgent[] = [
  { id: "claude-code", name: "Claude Code", version: "2.1.228", billing: "plan", state: "ready", reason: null, sign_in: null },
  { id: "codex", name: "Codex", version: "0.147.0", billing: "plan", state: "ready", reason: null, sign_in: null },
  { id: "gemini", name: "Gemini CLI", version: "0.9.1", state: "needs_sign_in", reason: null, sign_in: null },
  { id: "pi", name: "Pi", version: "1.4.0", billing: "per_use", state: "ready", reason: null, sign_in: null },
];

export const AGENTS_EVERY_STATE: readonly InstalledAgent[] = [
  ...AGENTS,
  { id: "lantern", name: "Lantern", version: "0.4.1", state: "installed", reason: null, sign_in: null },
  { id: "quill", name: "Quill", version: "1.2.0", billing: "per_use", state: "failed", reason: { message: "no reply to its probe" }, sign_in: null },
];

export const AGENT_SIGNING_IN: InstalledAgent = {
  ...AGENTS[2],
  sign_in: { session_id: "agent-sign-in-gallery", method_id: "device-login", started_at_ms: Date.UTC(2026, 11, 8, 9, 30) },
};

export const SIGN_IN_METHODS: readonly SignInMethod[] = [
  { id: "device-login", name: "Device code", description: "a login page and a code", kind: "terminal" },
  { id: "api-key", name: "API key", description: null, kind: "agent" },
];

export const SIGN_IN_LINK = "https://login.example.test/device?code=WXYZ-1234";

export const AVAILABLE_AGENTS: readonly AvailableAgent[] = [
  { id: "opencode", name: "OpenCode", version: "1.0.3", state: "not_installed", installable: true, unavailable_reason: null, reason: null },
  { id: "goose", name: "Goose", version: "1.9.0", state: "not_installed", installable: false, unavailable_reason: "no build for this platform", reason: null },
  { id: "lantern", name: "Lantern", version: "0.4.1", state: "failed", installable: true, unavailable_reason: null, reason: { message: "the download stopped" } },
];

export const AGENT_OVERVIEW: AgentOverview = { agents: AGENTS.slice(0, 3), available: [...AVAILABLE_AGENTS] };

const DANA_ANTHROPIC: Account = {
  id: "anthropic-dana",
  agent_id: "claude-code",
  provider: "anthropic",
  provider_name: "Anthropic",
  identity: "dana@atlas.example",
  billing: "plan",
  plan_name: "Max",
  state: "signed_in",
  usage: { kind: "allowance", window: "week", used_ratio: 0.62, resets_at_ms: THURSDAY },
};

const TEAM_ANTHROPIC: Account = {
  ...DANA_ANTHROPIC,
  id: "anthropic-team",
  identity: "team@atlas.example",
  usage: { kind: "allowance", window: "week", used_ratio: 1, resets_at_ms: THURSDAY },
};

const DANA_OPENAI: Account = {
  id: "openai-dana",
  agent_id: "codex",
  provider: "openai",
  provider_name: "OpenAI",
  identity: "dana@atlas.example",
  billing: "plan",
  plan_name: "Plus",
  state: "signed_in",
  usage: { kind: "allowance", window: "week", used_ratio: 0.38, resets_at_ms: NEXT_WEEK },
};

const MAIN_OPENROUTER: Account = {
  id: "openrouter-main",
  agent_id: "pi",
  provider: "openrouter",
  provider_name: "OpenRouter",
  identity: "goblins-main",
  billing: "per_use",
  state: "signed_in",
  usage: { kind: "spend", currency: "USD", spent: 18.4, cap: 50 },
};

const DANA_GOOGLE: Account = {
  id: "google-dana",
  agent_id: "gemini",
  provider: "google",
  provider_name: "Google",
  identity: "dana@atlas.example",
  billing: "per_use",
  state: "signed_out",
};

export const ACCOUNT_ONE: readonly Account[] = [DANA_ANTHROPIC];
export const ACCOUNTS: readonly Account[] = [DANA_ANTHROPIC, DANA_OPENAI, TEAM_ANTHROPIC, MAIN_OPENROUTER, DANA_GOOGLE];
export const ACCOUNTS_AT_LIMIT: readonly Account[] = [TEAM_ANTHROPIC, DANA_ANTHROPIC];
export const OPEN_ACCOUNT_ID = DANA_ANTHROPIC.id;

export const MODELS: AgentModels = {
  models: [
    { id: "opus-5-5", name: "Opus 5.5", context_tokens: 1_000_000, input_price: 5, output_price: 25 },
    { id: "sonnet-5-5", name: "Sonnet 5.5", context_tokens: 1_000_000, input_price: 3, output_price: 15 },
    { id: "haiku-5", name: "Haiku 5", context_tokens: 200_000, input_price: 1, output_price: 5 },
    { id: "opus-next", name: "Opus preview" },
  ],
  modes: [
    { id: "default", name: "Default" },
    { id: "plan", name: "Plan" },
    { id: "accept-edits", name: "Accept edits" },
  ],
  efforts: [
    { id: "low", name: "Low" },
    { id: "medium", name: "Medium" },
    { id: "high", name: "High" },
  ],
  settable_efforts: ["low", "medium", "high"],
  selected: { model: "sonnet-5-5" },
  defaults: { model: "sonnet-5-5", effort: "high" },
  price_list: { source: "models.dev", dated_ms: Date.UTC(2026, 11, 11, 3), currency: "USD" },
};

export const KEYS: readonly ProviderKey[] = [
  { provider: "openrouter", provider_name: "OpenRouter", is_set: true, name: "goblins-main", used_for: ["images", "routing"], updated_at_ms: Date.UTC(2026, 11, 3, 12) },
  { provider: "elevenlabs", provider_name: "ElevenLabs", is_set: false, used_for: ["voices"] },
];
export const KEYS_ALL_SET: readonly ProviderKey[] = [KEYS[0]];

export const CEO_RUNNER: CeoRunner = { chat_id: "ceo-1", harness: "claude-code", model: "Opus 5.5" };

export const CEO_RUNNER_CHOICES: readonly CeoChoice[] = [
  { id: "opus", name: "Opus 5.5", harness: "claude-code", is_recommended: true, is_current: true },
  { id: "codex", name: "GPT-5.5 Codex", harness: "codex", is_recommended: false, is_current: false },
  { id: "pi", name: "Pi", harness: "pi", is_recommended: false, is_current: false },
];

export const USAGE: UsageReport = {
  month: "2026-12",
  plans: [
    { account_id: "anthropic-dana", provider: "anthropic", identity: "dana", window: "week", used_ratio: 0.62, resets_at_ms: THURSDAY },
    { account_id: "anthropic-team", provider: "anthropic", identity: "team", window: "week", used_ratio: 1, resets_at_ms: THURSDAY },
    { account_id: "openai-dana", provider: "openai", identity: "dana", window: "week", used_ratio: 1, resets_at_ms: NEXT_WEEK },
  ],
  keys: [{ provider: "openrouter", name: "goblins-main", currency: "USD", spent: 18.4, cap: 50 }],
  actions: {
    currency: "USD",
    repositories: [
      { repository: "atlas", minutes: 412, cost: 3.3 },
      { repository: "shop-api", minutes: 338, cost: 2.7 },
    ],
  },
};

export const USAGE_EMPTY: UsageReport = { month: "2026-12", plans: [], keys: [] };

/** A plan and a key that document no way to read their figures, and a host whose last read failed. */
export const USAGE_UNSOURCED: UsageReport = {
  month: "2026-12",
  plans: [USAGE.plans[0], { account_id: "google-dana", provider: "google", identity: "dana" }],
  keys: [{ provider: "elevenlabs", name: "voices-main" }],
  actions_failure: "GitHub Actions usage could not be read: gh is not signed in",
};

export const CONTEXTS: readonly GoblinContext[] = [
  {
    chat_id: "login",
    quest: "Login tests",
    goblin_name: "Pip",
    persona: "builder",
    window_tokens: 1_000_000,
    used_tokens: 843_000,
    compacts_at_ratio: 0.9,
    parts: [
      { kind: "messages", tokens: 772_000 },
      { kind: "tools", tokens: 47_000 },
      { kind: "system", tokens: 11_000 },
      { kind: "skills", tokens: 10_000 },
      { kind: "memory", tokens: 3_000 },
    ],
  },
  {
    chat_id: "checkout",
    quest: "Checkout review",
    goblin_name: "Moss",
    persona: "reviewer",
    window_tokens: 200_000,
    used_tokens: 61_000,
    cost: { amount: 1.84, currency: "USD" },
    compacts_at_ratio: 0.9,
    parts: [
      { kind: "messages", tokens: 38_000 },
      { kind: "tools", tokens: 9_000 },
      { kind: "system", tokens: 8_000 },
      { kind: "skills", tokens: 4_000 },
      { kind: "memory", tokens: 2_000 },
    ],
  },
  {
    chat_id: "deploy",
    quest: "Deploy script",
    goblin_name: "Rook",
    persona: "operations",
    window_tokens: 1_000_000,
    used_tokens: 912_000,
    compacts_at_ratio: 0.9,
    parts: [
      { kind: "messages", tokens: 861_000 },
      { kind: "tools", tokens: 30_000 },
      { kind: "system", tokens: 12_000 },
      { kind: "skills", tokens: 6_000 },
      { kind: "memory", tokens: 3_000 },
    ],
  },
  {
    chat_id: "export",
    quest: "Export speed",
    goblin_name: "Fig",
    persona: "tester",
    window_tokens: 200_000,
    used_tokens: 18_000,
    parts: [
      { kind: "messages", tokens: 6_000 },
      { kind: "system", tokens: 12_000 },
    ],
  },
];

export const CONTEXT_AS_REPORTED: GoblinContext = {
  chat_id: "audit",
  quest: "Audit logs",
  goblin_name: "Wren",
  persona: "builder",
  window_tokens: 200_000,
  used_tokens: 84_000,
  compacted_at_ms: FIXTURE_NOW - 3 * HOUR_MS,
  parts: [],
};

export const STORAGE: StorageReport = {
  kinds: [
    { kind: "worktrees", bytes: 8_100_000_000, is_regenerable: false },
    { kind: "build_caches", bytes: 6_400_000_000, is_regenerable: true },
    { kind: "package_stores", bytes: 3_900_000_000, is_regenerable: true },
    { kind: "agents", bytes: 1_200_000_000, is_regenerable: false },
    { kind: "logs", bytes: 310_000_000, is_regenerable: true },
    { kind: "history", bytes: 2_200_000_000, is_regenerable: false },
  ],
  regenerable_limit_bytes: 20_000_000_000,
  measured_at_ms: FIXTURE_NOW,
};

export const STORAGE_FILLING: StorageReport = {
  kinds: [
    { kind: "worktrees", bytes: 8_100_000_000, is_regenerable: false, regenerable_bytes: 900_000_000 },
    { kind: "build_caches", bytes: 6_400_000_000, is_regenerable: true, regenerable_bytes: 6_400_000_000 },
    { kind: "package_stores", bytes: 3_900_000_000, is_regenerable: true, regenerable_bytes: 2_000_000_000 },
    { kind: "agents", bytes: 1_200_000_000, is_regenerable: false, regenerable_bytes: 300_000_000 },
    { kind: "logs", bytes: 310_000_000, is_regenerable: true, regenerable_bytes: 0 },
    { kind: "history", bytes: 2_200_000_000, is_regenerable: false, regenerable_bytes: 0 },
  ],
  regenerable_limit_bytes: 20_000_000_000,
  measured_at_ms: FIXTURE_NOW,
  reclaimable_bytes: 9_600_000_000,
  disk: { free_bytes: 3_000_000_000, floor_bytes: 1_073_741_824, level: "warn" },
  held: [{ what: "worktrees/atlas/quest-7", why: "its work has not landed" }],
};

const archivedUnit = (kind: ArchivedUnit["kind"], id: string, project_id: string, settled_at_ms: number, bytes: number): ArchivedUnit => ({
  kind,
  id,
  project_id,
  settled_at_ms,
  month: new Date(settled_at_ms).toISOString().slice(0, 7),
  bytes,
  ...(kind === "turns" ? { chat_id: "ceo" } : {}),
});

export const ARCHIVED_CHAT_UNIT = archivedUnit("chat", "chat-pip-lint", "atlas", Date.UTC(2026, 10, 18, 12), 1_400_000);

export const ARCHIVE_LISTING: ArchiveListing = {
  chat: {
    units: [archivedUnit("chat", "chat-moss-notes", "atlas", Date.UTC(2026, 11, 2, 12), 380_000), ARCHIVED_CHAT_UNIT, archivedUnit("chat", "chat-loose", "", Date.UTC(2026, 9, 21, 12), 92_000)],
    next: null,
  },
  turns: { units: [archivedUnit("turns", "ceo--turn-000", "atlas", Date.UTC(2026, 10, 3, 12), 2_600_000)], next: null },
};

export const ARCHIVED_CHAT: Archived = {
  archived: ARCHIVED_CHAT_UNIT,
  record: { name: "Pip", spec: { title: "Fix the lint warnings in the billing page", kind: "claude_code", model: null } },
  turns: [
    { id: "turn-1", state: "completed", text: "Fix the lint warnings in the billing page and keep the tests passing", created_at_ms: Date.UTC(2026, 10, 4, 12), updated_at_ms: Date.UTC(2026, 10, 4, 12) },
    { id: "turn-2", state: "failed", text: "Run the billing tests again", error: "the agent stopped answering", created_at_ms: Date.UTC(2026, 10, 4, 13), updated_at_ms: Date.UTC(2026, 10, 4, 13) },
  ],
  replies: [
    {
      turn_id: "turn-1",
      messages: [
        "I'll start with the lint report for the billing page.",
        "Fixed all six warnings in billing-page.tsx: two unused imports, three missing dependency entries and one implicit any. The billing tests still pass.",
      ],
    },
    { turn_id: "turn-2", messages: [], cut: "the reply could not be read: a part of its journal is missing from the archive" },
  ],
};

export const BACKUP_TAKEN: BackupTaken = {
  operation_id: "backup-gallery",
  backup: "/media/disk/goblins-backup",
  state_dir: "/home/dana/.goblins",
  bytes: 14_000_000,
  files: [
    { path: "archive/2026-11.sqlite3", bytes: 2_600_000 },
    { path: "dispatch-policy.json", bytes: 1_200 },
    { path: "installation.json", bytes: 400 },
    { path: "state.sqlite3", bytes: 11_398_400 },
  ],
  created_at_ms: FIXTURE_NOW,
  left_out: ["agents", "chats", "secrets", "worktrees"],
};

const STATE_DIR = "/home/dana/.goblins";

export const UNINSTALL_PLAN: UninstallPlan = {
  state_dir: STATE_DIR,
  install_dir: "/home/dana/.local/share/goblins",
  remove_data: true,
  removes: [
    { path: "/home/dana/.local/share/goblins/versions", what: "the installed engine versions" },
    { path: `${STATE_DIR}/state.sqlite3`, what: "the engine's database with its write-ahead files; it is in the backup" },
    { path: `${STATE_DIR}/worktrees/atlas/quest-3`, what: "a managed worktree with nothing unlanded, uncommitted or ignored in it" },
  ],
  keeps: [
    { path: `${STATE_DIR}/worktrees/atlas/quest-7`, why: "it holds commits that have not landed in its project" },
    { path: `${STATE_DIR}/secrets`, why: "saved keys; a backup does not hold them" },
    { path: "/home/dana/projects/atlas", why: "a registered project's own repository is never touched" },
  ],
  notes: ["No branch is removed in any repository.", "This list was read while Goblins runs. The uninstall reads it again once Goblins has quit."],
};

export const DOCTOR: DoctorReport = {
  version: "0.1.0",
  platform: "linux",
  architecture: "x86_64",
  runtime: { name: "herdr-core", required_version: "0.1.23" },
  resources: {
    snapshot: { total_memory_bytes: 16_000_000_000, available_memory_bytes: 9_600_000_000, disk_available_bytes: 120_000_000_000 },
    policy: { disk_floor_bytes: 1_000_000_000 },
    budget: { memory_available_for_jobs_bytes: 6_400_000_000 },
    enforcement: { available: false, backend: null, reason: "systemd-run is not on this computer" },
  },
  dictation: { configuration_ready: false },
  harnesses: [
    { project_id: "atlas", routing: { selected_profile_id: "claude-code" }, error: null, acp_error: null },
    { project_id: "shop-api", routing: { selected_profile_id: null }, error: null, acp_error: null },
  ],
};

export const PROJECTS: readonly ProjectRef[] = [
  { id: "atlas", name: "atlas" },
  { id: "shop-api", name: "shop-api" },
  { id: "notes-site", name: "notes-site" },
];

export const ENVIRONMENT_EMPTY: Environment = { variables: [], requests: [] };

export const ENVIRONMENT_SHARED: Environment = {
  variables: [
    { name: "LOG_LEVEL", is_secret: false, value: "info", updated_at_ms: Date.UTC(2026, 10, 20, 12), agent_ids: [] },
    { name: "NODE_ENV", is_secret: false, value: "development", updated_at_ms: Date.UTC(2026, 10, 20, 12), agent_ids: [] },
    { name: "REGISTRY_TOKEN", is_secret: true, updated_at_ms: Date.UTC(2026, 11, 2, 12), agent_ids: [] },
  ],
  requests: [],
};

export const ENVIRONMENT_ATLAS: Environment = {
  variables: [
    { name: "DATABASE_URL", is_secret: true, updated_at_ms: Date.UTC(2026, 11, 5, 12), agent_ids: ["claude-code", "codex"] },
    { name: "LOG_LEVEL", is_secret: false, value: "debug", updated_at_ms: Date.UTC(2026, 11, 6, 12), agent_ids: [] },
  ],
  requests: [],
};

export const ENVIRONMENT_WAITING: Environment = {
  variables: ENVIRONMENT_ATLAS.variables,
  requests: [{ name: "PAYMENTS_TOKEN", quest: "Checkout review", card_id: "card-7" }],
};

export const CONNECTORS: readonly Connector[] = [
  { id: "github", label: "GitHub", enabled: true, allowed_tools: ["search_issues", "get_pull_request", "create_review"] },
  { id: "supabase", label: "Supabase", enabled: true, allowed_tools: ["list_projects", "run_query"] },
  { id: "context7", label: "Context7", enabled: true, allowed_tools: ["query_docs"] },
  { id: "vercel", label: "Vercel", enabled: false, allowed_tools: [] },
];

const STAGE = { connectors: [] };

export const PLAYBOOKS: readonly Playbook[] = [
  {
    id: "design-work",
    title: "Design work",
    when_to_use: "A new or reworked screen where the look matters.",
    default_tier: "deep",
    rules: ["Read DESIGN.md first."],
    stages: [
      { ...STAGE, id: "research", title: "Research references", role: "plan" },
      { ...STAGE, id: "direction", title: "Propose a direction as pictures", role: "plan" },
      { ...STAGE, id: "build", title: "Build from tokens", role: "implement" },
      { ...STAGE, id: "critique", title: "Critique against DESIGN.md", role: "review" },
      { ...STAGE, id: "browser-test", title: "Browser test with screenshots", role: "verify" },
    ],
  },
  {
    id: "bug-fix",
    title: "Bug fix",
    when_to_use: "Something that should work is broken.",
    default_tier: "standard",
    rules: [],
    stages: [
      { ...STAGE, id: "reproduce", title: "Reproduce with a failing test", role: "implement" },
      { ...STAGE, id: "fix", title: "Fix the root cause", role: "implement" },
      { ...STAGE, id: "review", title: "Independent review", role: "review" },
      { ...STAGE, id: "test", title: "Test the fix", role: "verify" },
    ],
  },
  {
    id: "new-feature",
    title: "New feature",
    when_to_use: "A new capability that needs a plan.",
    default_tier: "standard",
    rules: [],
    stages: [
      { ...STAGE, id: "plan", title: "Plan with an acceptance contract", role: "plan" },
      { ...STAGE, id: "build", title: "Build the feature", role: "implement" },
      { ...STAGE, id: "review", title: "Independent review", role: "review" },
      { ...STAGE, id: "test", title: "Test the feature", role: "verify" },
      { ...STAGE, id: "finish", title: "Finish and hand over", role: "implement" },
    ],
  },
  {
    id: "security-review",
    title: "Security review",
    when_to_use: "An audit where the result is a report.",
    default_tier: "critical",
    rules: [],
    stages: [
      { ...STAGE, id: "scan", title: "Read-only scan", role: "review" },
      { ...STAGE, id: "review", title: "Independent review of the scan", role: "review" },
      { ...STAGE, id: "report", title: "Write the report", role: "plan" },
    ],
  },
];

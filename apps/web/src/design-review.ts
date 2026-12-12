import type { Decision } from "./decision-queue.ts";
import type { FeatureId } from "./feature-map.ts";
import type { BudgetCard, ElicitationCard, EventCard, KeyCard, OwnerCard, SignInCard } from "./owner-cards-api.ts";
import type { TileContent } from "./shell/tile-layout.ts";

export const TILES = {
  goblin: "Live actions and a composer beside the CEO",
  artifact: "One bounded work sample with its own title",
  crew: "Equal squares with a portrait or show and one state mark",
  "command-center": "One decision at a time, with the count on the entry",
  settings: "Section list and one body, stacked on a phone",
  help: "Ask the CEO, tour, ideas, starting points and keys",
  usage: "Monthly meters, costs and reset times",
  quests: "Project rows leading to a stage map and checks",
  terminal: "One title above the picker or opaque terminal",
  connections: "One list leading to connector details",
  browser: "Site previews or a bounded page below one address line",
  files: "Folder rows leading to an opaque file view",
  git: "Section menu and one list leading to work or history",
  launcher: "Search above nine tools and recent work",
} satisfies Record<TileContent["kind"], string>;

export const DECISIONS = {
  question: "Question, recommended answer, free reply and Send decision",
  permission: "Command or edit, folder and permission choices",
  approval: "Connector, requested operation and a single approval",
  plan: "Plan and notes with one answer for the whole review",
  "decision-model": "Proposed routing change with apply and decline",
  "sign-in": "Agent identity and the next sign-in step",
  key: "Recipient, reason and one masked field",
  elicitation: "Agent request and a field or an address",
  budget: "DESIGN.md:29,44,46,87: Command Center shows the stopped quest, reason, repair count and reported checking tier with Open quest as its one primary action",
  unreadable: "Plain failure without exposing the rejected payload",
  landing: "Landing evidence and only the actions still available",
  event: "One notice or review with a single next action",
} satisfies Record<Decision["kind"], string>;

export const OWNER_FEATURES = {
  sign_in: "sign-in-card",
  key: "key-card",
  elicitation: "elicitation-card",
  budget_spent: "budget-card",
  unreadable: "unreadable-card",
  review: "review-card",
  shipped: "notice-shipped",
  update_ready: "notice-update",
  ceo_stopped: "notice-stopped",
} as const satisfies Record<OwnerCard["kind"], FeatureId>;

export const STEPS = {
  not_signed_in: "sign_in",
  expired: "sign_in",
  provider_key: "key",
  project_secret: "key",
  field: "elicitation",
  address: "elicitation",
  mechanical: "budget_spent",
  standard: "budget_spent",
  deep: "budget_spent",
  critical: "budget_spent",
  failed: "ceo_stopped",
  cancelled: "ceo_stopped",
  uncertain: "ceo_stopped",
} satisfies Record<SignInCard["cause"], "sign_in"> &
  Record<KeyCard["need"]["kind"], "key"> &
  Record<ElicitationCard["ask"]["kind"], "elicitation"> &
  Record<NonNullable<BudgetCard["tier"]>, "budget_spent"> &
  Record<Extract<EventCard, { kind: "ceo_stopped" }>["state"], "ceo_stopped">;

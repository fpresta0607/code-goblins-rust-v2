# Owner-managed task dispatch

This development checkpoint adds optional V1-inspired routing and universal task instruction snapshots to the existing Rust task engine. It is not a complete port of the legacy Go routing contract or a live provider qualification.

## Enable

1. Register the project and configure eligible harness/auth/environment profiles in Connections.
2. Copy `examples/dispatch-policy.json` to the private controller state directory as `dispatch-policy.json`. Replace every placeholder with a model actually supported by the named profile. On Unix run `chmod 600 dispatch-policy.json`; the owner must match the controller user. Do not put credentials in this file. Do not store it in a project checkout.
3. In the task form, leave worker and reviewer on Automatic routing and their model fields empty to apply the policy. Choose optional project skills under Base, models & skills. Explicit selections bypass the relevant automatic model policy.
4. Inspect the task card for frozen lane decisions, reason notes, and skill fingerprints. Changes to policy do not modify already-created tasks.

## Policy

- `default_lane`, `mechanical_lane`, `escalation_lane` and `review_lane` name entries in `lanes`. Each entry identifies an integration `profile_id`, explicit `model`, and optional `effort` (`low`, `medium`, `high`, `xhigh`). Effort is implemented for native Codex and Claude Code; unsupported combinations must fail rather than silently dropping the requested effort.
- `fallbacks` lists eligible substitutes in order. High-risk work tries only its escalation lane and its declared alternatives. Catalog capability, project and authentication rules remain authoritative.
- `roles` optionally selects lanes for implementation, repair and review; planning uses the lead. Review is read-only. With automatic role choices, review excludes the vendor/model combinations selected for the lead and writing stages. Explicit model choices are not silently overridden. Separate deterministic verification always runs the exact configured command.
- `quota` holds imported observations scoped to a profile and model, with window name, remaining percentage, observation time and optional reset time (Unix milliseconds). Only observations within `quota_max_age_seconds` and not past reset can enforce the `start_floor_percent`. Unknown quota does not establish capacity or proof of allowance. This is not a provider API or a cost meter.
- `skills` contains owner-approved text, a list of stages (`plan`, `implement`, `repair`, `review`), and a list of allowed registered project IDs. Use `["*"]` for an intentional all-project grant. Three built-in stage skills always apply. The authenticated `GET /v2/projects/{id}/task-skills` returns only scoped names, stages, hashes and whether a skill is automatic, not the text. `POST /v2/tasks` accepts `skills` as an array of names. No agent may elevate its permissions using a skill.

## V1 parity and qualification boundaries

Implemented in source: conservative task classification, pre-dispatch model/effort selection, configured lane fallback, role-specific agent templates, owner-supplied model allowance observations, scoped skill discovery and frozen hashes, read-only dependency diagram, resource measurement age. Existing delivery stages, project isolation and worktree receipts remain the authority. A portfolio node reaching Ready does not mean its PR was merged.

Not implemented or not qualified: full V1 brief classification and scout workflow, model-based classification, continuous provider quota/account discovery, provider usage and performance history, post-admission re-routing/escalation, complete original skill collection and skill loaders for arbitrary interactive sessions, arbitrary ACP execution, distributed jobs, and authenticated model/effort qualification. Native launch and review restrictions remain in force. The owner must run the release roadmap's live tests before claiming parity.

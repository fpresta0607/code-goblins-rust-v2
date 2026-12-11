# Owner-managed task dispatch

This development checkpoint adds optional V1-inspired routing and universal task instruction snapshots to the existing Rust task engine. It is not a complete port of the legacy Go routing contract or a live provider qualification.

## Enable

1. Register the project and configure eligible harness/auth/environment profiles in Connections.
2. Copy `examples/dispatch-policy.json` to the private controller state directory as `dispatch-policy.json`. Replace every placeholder with a model actually supported by the named profile. On Unix run `chmod 600 dispatch-policy.json`; the owner must match the controller user. Do not put credentials in this file. Do not store it in a project checkout.
3. In the task form, leave worker and reviewer on Automatic routing and their model fields empty to apply the policy. Choose optional project skills under Base, models & skills. Explicit selections bypass the relevant automatic model policy.
4. Inspect the task card for frozen lane decisions, reason notes, and skill fingerprints. Changes to policy do not modify already-created tasks.

## Import an existing Goblins configuration

The running engine imports a V1 routing table and its decide block itself:

```sh
goblinsd --state-dir "$STATE" v1-import --from /absolute/path/to/routing.json
goblinsd --state-dir "$STATE" v1-import --from /absolute/path/to/routing.json --apply
```

V1 harness names map to registry agents through `crates/goblins-core/catalog/v1-harnesses.json`.
The routing table is written as the private `dispatch-policy.json` with mode 0600, and an existing different table is refused rather than replaced.
A decide block becomes the decision model's settings with its projects recorded as granted by the import; it then needs only the provider's key.
Its model is never marked as the owner's choice, and a model over the price ceiling or with no listed price is applied only with `--allow-unbounded-model`.
It turns the model on only when its V2 settings are untouched; once they were changed in V2 and it is off, it stays off and the report says so.
Without `--apply` the import is a dry run: it writes nothing and names every V1 key it does not carry, such as fault switch rules, tiers, notes, a paid last resort and the key variable, the model's price against the owner's price ceiling, and the projects it would grant.
A second import of the same table writes nothing.

The owner-side script below remains for skills and quota observations. It is a Python 3 standard-library tool for Linux, macOS and WSL. It writes only the private policy file and never signs in, invokes agents, or grants tools. Keep the V1 checkout separate from V2.

```sh
STATE="$HOME/.local/state/goblins-v2"
# Use the state directory already initialized by the controller (0700).
python3 scripts/dispatch-policy.py --policy "$STATE/dispatch-policy.json" \
  import-v1-routing /absolute/path/to/code-goblins/data/routing.json \
  --profile codex=codex-personal --profile codex=codex-secondary \
  --profile claude=claude
```

Map every V1 harness to an actual registered V2 profile. The importer copies explicit model/effort choices, default/escalation/mechanical/review lanes, declared fallback order, role preferences and quota reserve. V1 `fix` maps to repair; `review` and `verify` supply independent review candidates, never the deterministic command. It starts with no imported quota observations. The importer does not automatically enable the V1 `decide` block, subagent settings, runtime switching rules or provider billing controls. Configure the explicit V2 decision-model grant below after reviewing disclosure and cost. It refuses an active paid last-resort lane rather than silently enabling spend. It does not verify that any named model is entitled or installed. Review the generated JSON and qualify accounts before starting tasks. Existing policies are refused unless `--replace` is supplied; replacement preserves existing skills but clears quota observations and disables any prior decision-model grant until explicitly reconfigured.

Import a portable skill only after reading it and adapting any V1 command names or dependencies to the V2 interface:

```sh
python3 scripts/dispatch-policy.py --policy "$STATE/dispatch-policy.json" \
  import-skill /absolute/path/to/SKILL.md --name regression-review \
  --project atlas --stage review
```

The exact UTF-8 text is copied as an instruction snapshot, including any front matter. The importer does not resolve linked scripts, references or plugin dependencies. Each project and stage must be granted explicitly. Use `--project '*'` only for a deliberate global grant. A repeated name requires `--replace`; built-ins cannot be overwritten. Import writes are atomic, with private ownership and permissions enforced. Selecting the skill in Home freezes its text/hash for that new task. Existing active tasks are unchanged.

A reviewed portable pack can be imported atomically instead of one skill at a time:

```sh
python3 scripts/dispatch-policy.py --policy "$STATE/dispatch-policy.json" \
  import-skill-pack examples/v2-skill-pack.json --project atlas
```

The eight supplied instructions adapt V1 operational intent to the existing Rust stage and tool boundaries, including design and site inventory guidance. Review the exact text first. They do not install linked skills, dispatch agents, grant tools, or implement a crawler. The import refuses duplicates and applies the same explicit project scope to every entry. The separate CEO playbook is available on demand through the authenticated, owner-bound MCP bridge; it is not imported into worker prompts. See [V1 skill migration](v1-skill-migration.md) for provenance and remaining parity gaps.

## Multi-account allowance and decision models

A lane may include `"alternate_profiles": ["codex-secondary", "codex-third"]`. These refer to real, independently configured integration profiles with separate authentication/environment settings. Each candidate must be catalog-eligible for the project and have the same vendor as the primary profile. An account change preserves the lane model and effort. Only pre-admission selection is supported. Existing sessions never silently change their login or retry accepted turns. Profiles sharing the same provider login do not create extra allowance.

For an owner-managed quota exporter, periodically call the atomic importer with its observed values, not guessed percentages or import-time timestamps:

```sh
python3 scripts/dispatch-policy.py --policy "$STATE/dispatch-policy.json" record-quota /path/to/observations.json
```

For continuous ingestion while an owner-configured supported exporter is running, use:

```sh
python3 scripts/dispatch-policy.py --policy "$STATE/dispatch-policy.json" \
  watch-quota /private/path/to/observations.json --interval-seconds 15
```

The snapshot must be a private regular file owned by the controller user. The watcher never invokes a provider or exporter itself. It suppresses unchanged writes, retains source timestamps, and leaves prior data to age out if the exporter fails. Use `--once` for a single checked import. The controller's existing `require_fresh_quota` setting can hold automatic starts when observations become unknown.

Example input shape (timestamps below are illustrative, not real provider measurements):

```json
{"observations":[{"profile_id":"codex-personal","model":"your-configured-model","window":"weekly","remaining_percent":8,"observed_at_ms":1000,"resets_at_ms":2000}]}
```

The importer rejects future, stale-overwriting, conflicting, unknown-profile/model and malformed observations. It preserves unrelated accounts. Every admission and the Connections allowance panel reread the private policy. Use `"require_fresh_quota": true` if automatic selection must hold when no current observation exists. This is an integration boundary for supported provider exporters, not a universal subscription quota API. No log scraping or paid requests are used for quota collection.

The decision model is not part of this file.
It is switched in Settings, where the owner chooses the provider and model from the price catalog, the daily cap of calls, the confidence floor, whether the lane may go below the rules' lane, the price ceiling and the projects whose briefs may be sent.
The CEO may read it, turn it off, turn it on only by quoting the owner's newest message, and propose a card that the owner's press applies exactly.
It asks one closed question with no tools, through the address the catalog records for the provider, with the key the owner saved for that provider, in one of two wire formats chosen by the model's record: chat completions with a strict JSON schema, or the System One choice format.
The ask is the task's text without its boilerplate sections, code spans and paths, and it is not sent when it holds a stored secret.
Every call is recorded with a closed reason code, its tokens and its cost from the dated price list, or its worst case when the reply reports no usage; an unfinished call counts as uncertain and is never repeated.
The built-in rules class the task whenever the model is off, not granted for the project, without a key, over its cap, below the floor, slow, wrong or uncertain.

## Policy

- `default_lane`, `mechanical_lane`, `escalation_lane` and `review_lane` name entries in `lanes`. Each entry identifies an integration `profile_id`, optional ordered `alternate_profiles`, explicit `model`, and optional `effort` (`low`, `medium`, `high`, `xhigh`). Effort is implemented for native Codex and Claude Code; unsupported combinations must fail rather than silently dropping the requested effort.
- `fallbacks` lists eligible substitutes in order. High-risk work tries only its escalation lane and its declared alternatives. Catalog capability, project and authentication rules remain authoritative.
- `roles` optionally selects lanes for implementation, repair and review; planning uses the lead. Review is read-only. With automatic role choices, review excludes the vendor/model combinations selected for the lead and writing stages. The security review and the adversarial test share one template on the escalation lane and its fallbacks, excluding every vendor/model chosen to plan, implement, repair or review, and routing records that choice under both `security_review` and `adversarial_test`. Excluding the reviewer trades strength for independence: when the review takes the escalation lane, the risk checks run on a fallback lane, a weaker model if the fallbacks are weaker. When no lane is left, only a critical task is refused at creation, with the reason; a task of a lower tier is created without an adversary, and if its tier is raised to critical later, both risk checks run on the reviewer's template. With an explicit reviewer or no policy, both risk checks run on the reviewer's template. Task creation refuses a reviewer on the implementer's or repairer's agent, and an adversary on the implementer's, repairer's or reviewer's agent. A checking stage whose template is the implementer's or repairer's agent is not started, and the task stops for attention with that reason. Explicit model choices are not silently overridden. Separate deterministic verification always runs the exact configured command.
- `quota` holds imported observations scoped to a profile and model, with window name, remaining percentage, observation time and optional reset time (Unix milliseconds). Only observations within `quota_max_age_seconds` and not past reset can enforce the `start_floor_percent`. Unknown quota does not establish capacity or proof of allowance. This is not a provider API or a cost meter.
- `risk_paths` lists path patterns that make any task whose claimed paths or real diff touch them critical, in addition to the built-in risk paths and the project's own `.goblins/rules.json`. A pattern written as a bare folder covers the files under it.
- `skills` contains owner-approved text, a list of stages (`plan`, `implement`, `repair`, `review`), and a list of allowed registered project IDs. Use `["*"]` for an intentional all-project grant. Three built-in stage skills always apply. The authenticated `GET /v2/projects/{id}/task-skills` returns only scoped names, stages, hashes and whether a skill is automatic, not the text. `POST /v2/tasks` accepts `skills` as an array of names. No agent may elevate its permissions using a skill.

## V1 parity and qualification boundaries

Implemented in source: V1's eleven task classes with their ordered patterns, pre-dispatch model/effort selection, configured lane fallback, role-specific agent templates, owner-supplied model allowance observations, scoped skill discovery and frozen hashes, read-only dependency diagram, resource measurement age. Existing delivery stages, project isolation and worktree receipts remain the authority. A portfolio node reaching Ready does not mean its PR was merged.

Not implemented or not qualified: the scout workflow, direct provider quota/account discovery, provider usage/cost and performance history, post-admission re-routing/escalation, complete original skill collection and skill loaders for arbitrary interactive sessions, arbitrary ACP execution, distributed jobs, and authenticated decision-model/account/effort qualification. The optional decision classifier, same-model account pools and allowance UI are source implementations with authored Rust tests, not verified live integrations. Native launch and review restrictions remain in force. The owner must run the release roadmap's live tests before claiming parity.

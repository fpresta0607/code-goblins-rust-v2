# Goblins V2

This is the standalone Rust workspace for Goblins V2.
The legacy Go checkout is a separate project and must not become a runtime dependency.

## Ownership

- `crates/goblins-core`: durable state, scheduling, resource policies, context, workflows, and the Herdr adapter.
- `crates/goblinsd`: CLI, authenticated loopback HTTP API, and web application delivery.
- `apps/web`: the React Home workspace and reusable components adopted from Code Goblins.
- `docs`: architecture, supported capabilities, and operational instructions.

Herdr Core owns persistent terminals and supported process lifecycle.
Do not add a second PTY daemon, screen-scraping scheduler, or coding-agent reasoning loop.
Use existing project commands for checks.
Keep ambiguous mutations visible and never automatically repeat a possibly completed launch or input.
A successful process exit does not mean work is verified or delivered.
Resource reservations are admission estimates; only report hard limits when the actual job has been placed under supported enforcement.

## Product and design

**Required for every Goblins UI contributor, regardless of harness:** read [the canonical Workshop design system](docs/design-system/README.md) and [the repository UI skill](.agents/skills/goblins-ui/SKILL.md) before editing React, UI schemas, desktop/mobile, artwork or motion. Use the existing component system and role-backed character identity. These rules apply to Codex, Claude Code, Pi, ACP and external contributors; they do not apply Goblins branding to client projects.

Purpose before decoration: start with the actual user task, information hierarchy, clear controls and accessibility. Give each functional component a deliberate Goblins visual identity where it improves comprehension or character. Do not turn routine work into a game mechanic, add ornamental panels that obstruct content, or substitute animated states for factual runtime evidence. Keep dense code, terminal output and review evidence readable, quiet and efficient. Game-first artistry and practical native-quality interaction are complementary.

Read `DESIGN.md`, `docs/native-command-center.md`, and `docs/desktop-lifecycle.md` before changing the UI, CEO orchestration, browser, native shell or ACP integration. These documents describe the next build requirements, not completed functionality.

## Development

Read the relevant code before editing.
Preserve uncommitted work and do not merge or publish without authorization.
Use `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and focused `cargo test` checks appropriate to the change.
Use `npm run build` in `apps/web` for the React app.
Keep machine-local state and secrets outside the repository.
Document actual verification limits rather than claiming mock tests prove live-provider or host integration.

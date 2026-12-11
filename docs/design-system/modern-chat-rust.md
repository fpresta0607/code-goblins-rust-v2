# Modern Chat: Rust and ACP integration contract

Preserve the original V1 Modern Chat interaction model, not its old terminal observation/configuration machinery. This contract describes current source facts and the next engineering work; it is not release evidence.

## Current implementation at the design continuation

- Rust owns ChatRecord, TurnRecord and the durable sequenced ChatEvent journal.
  The public record exposes chat ID, the goblin's generated name, title/kind/model, cwd, turns and queue/steering/takeover state; it does not expose the full frozen harness profile.
- ACP initializes protocol v1, opens/loads the session, binds the provider session ID, and configures model/thought level through supported session options. The configure path verifies the final selected values before prompt execution. The journal projects text chunks, tool lifecycle, plan, usage, negotiated capabilities and confirmed requested configuration. Arbitrary provider metadata is not forwarded. The existing frontend now displays recorded model and confirmed per-turn configuration; do not substitute a default or same-vendor profile for the actual session.
- The Rust AG-UI endpoint projects durable journal rows into standard AG-UI events, described under Shared AG-UI transport continuation. The React UI observes an active turn through that stream with the official AG-UI client and falls back to the shared cursor journal observer with bounded paging. Two views of the same turn share observation; closing a view cancels only reads. The current frontend retains the last 30 turns initially, not full list virtualization.
- A2UI and validated VisualMessage currently share rendering between chat and Command Center. The design-system registry distributes presentation source, not a new protocol or authority. Scrolls need a durable artifact record, scoped version/reopen operations and the same renderer.

## Implementation priorities

1. Inspect pinned ACP schema/types and current Context7/official API documentation before changing transport. Extend the existing adapter to publish bounded, redacted, typed session config option snapshots (including provider-reported selected values and supported choices) and supported updates. Keep opaque provider IDs as IDs, not guessed model names. Exclude secrets, auth method payloads, environment values and arbitrary tool arguments.
2. Establish a Rust-owned public projection of the actual effective profile, connector grants, model/mode/effort, configuration revision and freshness. Keep desired, configured, negotiated, confirmed and stale values distinct. Version and validate the projection. Apply config changes only via scoped existing controller operations or a new explicit idempotent controller operation. Do not send unsupported ACP config changes during an active turn; negotiate capability and enforce state/permission checks. Reconcile the returned full state because options may change other options. Never turn a UI draft or a server notification into a command.
3. Connect the React observer to the existing authenticated AG-UI observation endpoint without creating a second run. Keep one subscription per controller/chat/run, preserve cursor/journal ordering and stable message identity, and reconcile authoritative snapshots on reconnect. Test duplicate/out-of-order events, interruption, final message replacement, stale state, terminal receipts and closed/reopened tiles. Do not infer successful delivery from RUN_FINISHED.
4. Use one shared Modern Chat renderer for CEO and each crew member. Keep tool activity, agent plan, usage, attachments where supported, connector calls, handoff receipts, permission requests and evidence compact and expandable. Provide explicit unsupported/unknown states rather than simulated capabilities. Add live tool lifecycle projections where validated by AG-UI, without leaking raw protocol records or privileged arguments.
5. Use one versioned typed A2UI catalog and a scoped action registry for Chat, Command Center, Scroll and docked artifact. Render the same durable artifact/decision in multiple places, with current revision and scope, rather than duplicate state. Only authorized controller actions can mutate records; agent payloads cannot select executable React/HTML/JS or grant themselves tools.
6. Preserve V1's composer ergonomics using the V2 Rust paths: model/effort/mode and connector controls must match actual advertised and effective capabilities. Attachments need real scoped content handling and provider support, not a Files navigation button relabeled as attachment. Queue/steer/send/stop remain explicit, capability-aware, idempotent operations. Keep provider logo and Goblin identity separate.
7. Qualify with real ACP adapters and native providers, two simultaneous observers, local/remote scope, controller disconnect/reconnect, project switch, profile change, permission expiration, narrow docks/mobile, and reduced motion. Benchmark CPU, memory, event render count and message latency against the V1 interaction target. Record exact commits, evidence and outstanding physical/provider checks; do not close a gate from design fixtures.

Source entry points: crates/goblins-core/src/harness/acp.rs, crates/goblins-core/src/harness/types.rs, crates/goblinsd/src/agui.rs, apps/web/src/use-turn-observation.ts, apps/web/src/shared-turn-observation.ts, apps/web/src/panes/chat.tsx, apps/web/src/panes/visual-message.tsx, apps/web/src/panes/command-center.tsx.

## Read-only provider configuration projection

The Home continuation adds the bounded version-1 `acp_config_options` journal observation. After session creation/load and verified setup, the existing ACP wrapper projects the provider-returned selected model, mode and thought level and up to 24 reported choices per category. Supported full `config_option_update` notifications for the bound session replace the observation. The AG-UI state snapshot exposes the same journal projection as `acpConfigOptions`. The React conversation shows the reported model and a compact disclosure for the reported options; unknown/unsupported options remain absent. Known injected secrets still pass through existing journal redaction. Other categories, descriptions, raw auth data and arbitrary metadata are not projected. No new config command, hard-coded provider model list, native-provider discovery, arbitrary model-vendor inference or AG-UI frontend transport is introduced. A completed turn's option report is historical, not proof of current availability or account entitlement.

Reference research: Context7 `/agentclientprotocol/agent-client-protocol`, ACP session/config option wire examples and full `config_option_update` snapshots. The implementation uses the existing pinned typed SDK, not draft `session/options` or boolean proposals. Source and fixture qualification are pending.

## Shared AG-UI transport continuation

The AG-UI observation endpoint is a view of the durable journal.
Every journal row becomes standard AG-UI events, and the last event of a row carries the row in `rawEvent`; a row no standard event describes travels alone as a `RAW` event with the source `goblins.journal`.
Text deltas become `TEXT_MESSAGE_START`, `TEXT_MESSAGE_CONTENT` and `TEXT_MESSAGE_END`, with one message ID per message, named after the journal row that opened it.
A tool call becomes `TOOL_CALL_START`, `TOOL_CALL_ARGS` and `TOOL_CALL_END` when it starts and `TOOL_CALL_RESULT` when it ends, and its progress updates travel as `RAW`.
Sub-agent activity is an `ACTIVITY_SNAPSHOT` attributed with `subagentRunId` to the sub-agent's session, without lifecycle events, because an ACP sub-agent session can outlive the turn that reported it.
Permission requests and answers are `ACTIVITY_SNAPSHOT` events, and a stream that delivered a request still unanswered ends its run with a `RUN_FINISHED` interrupt outcome that names it.
The answer still goes through the owner's permission route, because the endpoint does not accept AG-UI resume entries.
Turn state and telemetry are a `STATE_SNAPSHOT` at the start of each stream and `STATE_DELTA` patches after it.
Each SSE event that carries a row has that row's sequence as its event ID.
A request with `Last-Event-ID` replays the journal up to that row without sending it, so the next row arrives under the identities it was first given and no row is sent twice.
A message still open at that row is announced again under its own ID, and only new text follows.
The React observation pool reads the stream through the official `@ag-ui/client` at an exact pinned version and checks each carried row's run, turn and sequence before publishing it.
After a stream that delivered rows it reconnects with the last published row, and a stream that delivered nothing falls back to the authenticated journal reader at the last committed row.
A terminal AG-UI event never substitutes for controller state or verification; REST reconciliation still runs.
Historical settled turns use the journal directly.
Rust projection tests, HTTP tests against the real route, client tests and a browser fixture that drops the stream after every row cover this; a live ACP run is still required before C01 is closed.

Reference: Context7 `/ag-ui-protocol/ag-ui`, the [AG-UI 1.0 schema](https://github.com/ag-ui-protocol/ag-ui/blob/main/docs/spec/1.0/schema.mdx), the [HTTP and SSE binding](https://github.com/ag-ui-protocol/ag-ui/blob/main/docs/spec/1.0/basic/transports/http-sse.mdx) and the [subagent events](https://github.com/ag-ui-protocol/ag-ui/blob/main/docs/spec/1.0/events/subagents.mdx).
The binding itself has no stream resumption, so `Last-Event-ID` is a Goblins addition on the observation endpoint that a consumer ignoring SSE event IDs can leave unused.

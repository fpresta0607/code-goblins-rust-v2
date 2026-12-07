# Portfolio graphs and paired phone access

These are development implementations, not qualified release features. See [release roadmap](release-roadmap.md) and [handoff](development-handoff.md).

## Owner-authorized portfolio execution

Open Home's Portfolio CEO pane or use the CLI to submit an explicit graph of existing task requests. Each node contains a regular task request without its `id`; the scheduler records a stable generated ID before dispatch. Inspect the example and replace project IDs, profile IDs, instructions and verification gates before authorizing anything. Running the example can invoke your configured provider and its billing or subscription allowance. It is not an automatic test.

```sh
goblinsd portfolio submit --file examples/portfolio-plan.json
goblinsd portfolio list
goblinsd portfolio stop three-project-docs
```

The assigned writable CEO conversation may call `goblins_propose_graph` with `{ "id": "stable-request-id", "plan": { ... } }` using the same plan structure. The controller checks the current owner-bound chat and persists an immutable proposal. A proposal has no launch, credential or approval authority. Home lists proposals, loads their full JSON for review, and requires separate owner authorization to start a plan. Other chats and read-only review cannot submit proposals. The owner may edit before submitting.

A dependency unlocks only when its recorded task reaches Ready. Ready is not a merge or delivery receipt. Tasks run in separate worktrees. The graph does not cherry-pick or merge a predecessor into a dependent task. For same-repository work that consumes previous code, integrate the predecessor and explicitly select the correct base before authorizing dependent work. Higher priority wins among eligible nodes, with earlier deadlines preferred for ties. The per-plan active-task threshold is advisory scheduling admission, not a machine-wide hard limit; the existing task service and resource reservations still control dispatch. Other submissions can race with the scheduler. `not_before_ms` and `deadline_ms` use UTC Unix milliseconds. Optional `repeat: {"runs": 3, "interval_seconds": 86400}` schedules a bounded new graph relative to completion, not a cron schedule or missed-run backfill. A stop or deadline prevents future claims; it does not cancel claimed tasks. A missing task after a durable claim is marked uncertain, never replayed automatically. Inspect the linked task, reconcile any effects and authorize a replacement explicitly if necessary.

## Optional phone gateway

The main controller must remain loopback-only. A separate listener serves a small installable mobile web app for project and task summaries and owner questions. Enable only behind a trusted HTTPS reverse proxy on a dedicated origin; this project does not provision the proxy, a public hostname or a tunnel.

```sh
goblinsd --state-dir "$HOME/.local/state/goblins-v2" serve \
  --hc /absolute/path/to/hc --ui-dist apps/web/dist \
  --mobile-listen 127.0.0.1:8417 \
  --mobile-origin https://goblins.example.com
```

Configure the proxy to forward only that separate mobile listener and preserve the exact public Host and Origin. Require valid TLS, limit requests, and never log pairing codes, cookies or answer bodies. Do not forward the owner controller or share its token. A paired device may see sensitive task titles, owner questions and answers for granted projects; grant only intended projects. Archived projects are excluded from new requests. In-flight responses may complete before revocation.

From the owner controller's CEO pane, select the intended projects and create a one-time code. Alternatively:

```sh
goblinsd mobile pair --label "My phone" --project alpha --project beta
goblinsd mobile list
goblinsd mobile revoke DEVICE_ID
```

Open the configured HTTPS origin on the phone and paste the code into the form, not a URL. The code expires after ten minutes and can only be redeemed once. A paired credential expires after 30 days, is stored only as a hash on the controller, and is sent by the browser as a Secure, HttpOnly, SameSite=Strict cookie. Revocation invalidates subsequent requests. Add the page to the phone home screen if the browser supports it. Only static application assets are cached; reconnect requires a new authenticated status request. No offline decisions are queued. Do not treat this as a full remote control client: chat, terminal, file/code review, browser and push notification access remain outside this gateway.

The gateway has authored API and database tests and a browser fixture. Live HTTPS proxy and real phone qualification are still required.

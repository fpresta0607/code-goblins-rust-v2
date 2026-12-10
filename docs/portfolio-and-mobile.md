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

The owner answers a stored proposal once, with the controller token.
`POST /v2/portfolio/proposals/{id}/approve` admits exactly the stored plan through the same checks as a direct submission, in the transaction that records the approval.
`POST /v2/portfolio/proposals/{id}/decline` takes `{"note": "..."}` with an optional note of at most 512 bytes, records the decline and admits nothing.
Repeating an identical answer returns the recorded outcome, and a proposal answered one way cannot be answered the other way.
The proposal listing shows `pending`, `approved` or `declined`, and the CEO reads the same state by repeating its identical proposal call.
An approval is refused while a different plan already uses the proposed plan ID, so decline a proposal the owner edited and submitted directly.

A playbook is a saved graph for one kind of work.
The assigned CEO lists them with `goblins_playbooks` and proposes one with `goblins_propose_playbook` and `{ "id": "stable-request-id", "playbook_id": "design-work", "project_id": "...", "objective": "..." }`.
The controller fills in the project and the objective and stores the result exactly like a `goblins_propose_graph` proposal, so the same owner review applies and nothing is launched.
The built-in playbooks are design work, bug fix, new feature and security review; Home reads the same list from `GET /v2/playbooks`.
A stage's skills must be approved for the project before its task can be dispatched, and its connectors are written into the task instruction with their free fallback.

A dependency unlocks only when its recorded task reaches Ready. Ready is not a merge or delivery receipt. Tasks run in separate worktrees. The graph does not cherry-pick or merge a predecessor into a dependent task. For same-repository work that consumes previous code, integrate the predecessor and explicitly select the correct base before authorizing dependent work. Higher priority wins among eligible nodes, with earlier deadlines preferred for ties. A plan's active-task threshold is compared with every active task the scheduler observes, including other plans' and manual tasks, and no task is claimed once active tasks reach the machine's session limit; the existing task service and resource reservations still control dispatch. Other submissions can race with the scheduler. `not_before_ms` and `deadline_ms` use UTC Unix milliseconds. Optional `repeat: {"runs": 3, "interval_seconds": 86400}` schedules a bounded new graph relative to completion, not a cron schedule or missed-run backfill. A stop or deadline prevents future claims; it does not cancel claimed tasks. A claim whose task row never appeared is dispatched again under its own task id, because creating the task is repeatable by that id. A linked task that is no longer observed is marked uncertain, never replayed automatically. Inspect the linked task, reconcile any effects and authorize a replacement explicitly if necessary.

## Limits apply to what is open

At most 64 proposals can await the owner's answer.
An answered proposal no longer counts, so the CEO can keep proposing for the life of the installation.
`GET /v2/portfolio/proposals` returns every unanswered proposal and the 64 most recently answered ones; an older proposal is still read by its ID.
At most 64 plans can be open, because the scheduler reads every open plan on each pass.
A plan is finished, and stops counting, once no node is waiting or being claimed and every claimed task is `ready` or cancelled.
A node whose task needs attention, is uncertain or was never observed keeps its plan open until the owner stops the plan; after a stop only tasks the controller is still driving keep it open.
A finished plan records `finished_at_ms` and is no longer reconciled, so its nodes show the states they held when it finished.
`GET /v2/portfolio/plans` returns every open plan and the 64 most recently finished ones.

A conversation takes at most 1000 turns and 1000 queued messages, and that limit also holds for the CEO conversation.
When the CEO conversation is full, its queue refuses the wake and `GET /v2/portfolio/ceo` shows the refusal in `wake.last_error`.
The owner then hands the role to a successor with `POST /v2/portfolio/ceo/successor` and `{ "project_id": "...", "chat_id": "the current CEO conversation", "profile_id": "..." }`.
The controller creates a new conversation in the same project and assigns it in one compare-and-set, so a stale request or a second client changes nothing.
The owner starts the successor with `POST /v2/portfolio/ceo/start`, exactly as for the first CEO; a handover never starts a conversation by itself.
The earlier conversation is never deleted: `GET /v2/portfolio/ceo` lists it in `previous`, its turns stay readable under `/v2/chats/{id}`, and it holds no CEO authority after the handover.
A wake the full conversation refused is delivered once to the successor after its first turn, and the owner's answers to what an earlier conversation proposed or asked reach the successor.
There is one CEO conversation at a time, and the role moves only by this owner request.

## What a controller pass reads

Each pass of the controller reads what is still open, not what ever existed: sessions that hold a reservation or wait for admission, verification gates that have not settled, tasks still being driven, open plans, and the changes since the last wake.
Partial indexes over the stored records keep those reads proportional to the open work.
A fixture test counts the SQLite steps of a pass with one task in an agent turn and one in its verification command, behind ten and behind five thousand finished tasks, proposals, plans and wakes, and requires about the same cost.
A quiet pass reads each open plan once and writes nothing when no plan changed, and it looks up only the tasks of claimed nodes, the tasks that waiting follow-ups continue and the active tasks, so unclaimed nodes that are not follow-ups add no lookups, and the chat service's step reads only conversations with open work.

## Follow-ups to held work

A follow-up hands more work to the goblin that already holds a task, in that task's own worktree and conversation, so no new session starts.
A plan node is a follow-up when it sets `follows` to an existing task ID; its `task` then carries only `project_id`, `title` and `instruction`.
A follow-up node cannot repeat, and the plan that carries it is proposed, reviewed and approved like any other plan.
The assigned CEO proposes a single follow-up with `goblins_propose_follow_up` and `{ "id": "stable-request-id", "task_id": "...", "project_id": "...", "instruction": "..." }`, where `project_id` is the project the request is about.
The scheduler claims a follow-up only while the task it continues is `ready`, and until then the node says that it is waiting for the held task.
The controller then adds one turn to the conversation that last wrote in the worktree, and the task runs verification and a new independent review before it is `ready` again.
A follow-up is refused, and nothing is stored or changed, when the task belongs to another project, is still running, is not `ready`, has a completed merge receipt, has lost its worktree, has reached its stage limit, has no finished conversation with a confirmed provider session, has unsettled sessions, tool operations or approvals, or when its agent last reported a context window at least 80 percent full.
The reply is `not_routed` with the reason and what to do instead, so the CEO starts a new session knowingly by proposing a new task.
An agent that reports no context figures is treated as having room.
For a task that is still running, the CEO sends the instruction with `goblins_task_message_send`; the worker reads it in its current implementing or repairing stage.
A claimed follow-up that the task did not record is dispatched again under its own follow-up id, because applying a follow-up is repeatable by that id.

With `portfolio=true`, `goblins_orchestration_current` also returns `work`: the live tasks and the ready tasks, newest first and at most 128 of each, and the 16 most recently cancelled ones, each with its project, title, state, branch, last activity time, why it waits for capacity and the conversation a follow-up would continue, with its goblin's name and the context figures its agent last reported.
A `work_not_listed` count says how many live, ready and cancelled tasks the list left out, and `work_project_id` lists one project's work.
The branch is empty while the worktree is detached, which it is until the owner commits to a task branch.
Fixture tests cover these rules; no live agent has received a follow-up.

## Grouping and project notes

The CEO's dispatch procedure, read with `goblins_ceo_playbook` and topic `ceo-dispatch`, tells it to put related requests for one project into one plan and to start a new session only for a new piece of work, another project, or a follow-up that was not routed.
This is guidance to the agent; the controller does not group requests itself.
A project's notes are its shared context entries, the store behind `goblins_context_list`, `goblins_context_search`, `goblins_context_write` and Home's context pane.
Each stage starts with a context pack of the project's notes and code that fit its budget, so the next session starts from them.
A writable task stage reads and saves the notes of the project its task serves, not of its private worktree project, and its prompt asks it to save what the next session must know before it finishes.
A stage saves only under an ID that begins with `agent-`, so it adds to the project's notes without replacing the owner's, and its notes can be told apart.
A read-only planning or review stage cannot save notes.
The CEO reads and saves the notes of its own project only; it has no access to another project's notes and asks that project's goblins to record what matters.
A project keeps at most 64 notes that goblins wrote in tasks and sessions, 16 that the CEO wrote and 64 that the owner wrote, each counted on its own.
A task keeps one goblin note and a session outside a task keeps one; when goblins have filled their share, a new note replaces the oldest unpinned note of a task that has ended, and only when every one belongs to a task still open or to a session is the write refused, naming the oldest by id, which the CEO with `goblins_context_remove` or the owner can remove.
The owner removes any note with `DELETE /v2/projects/{id}/context/{note}`; only the owner changes a pinned note.

## CEO and worker messages

A writable task stage and the assigned CEO can exchange instructions and concise progress or blockers through their existing MCP bridges. `goblins_task_message_send` accepts a stable `id` and `text`. The CEO supplies `task_id`. The controller derives a worker's task from its current stage and worktree. `goblins_task_messages` replays the conversation after a cursor, and `goblins_task_message_ack` records receipt of an incoming sequence. The SQLite ledger survives controller restart and carries the conversation into repair stages. Keep secrets and raw output in their existing scoped stores.

Messages operate within the existing authorization for a task. Read-only planning and review stages remain independent. Agents read their messages through the bridge during a turn.
An unread worker message wakes the CEO as described below.
A CEO message does not wake a worker, and provider-supported delivery into a running turn requires separate orchestration work.

## CEO wakes

The controller wakes the assigned CEO by queueing one message in its conversation, through the same durable queue Home and the phone use.
A wake is queued when a task becomes Ready, needs attention, becomes uncertain or is cancelled, when a worker message is unread, when the owner answers a question the CEO asked, when the owner approves or declines a proposal, when a plan node could not be started, when a goblin asks the owner a question, when Away is switched, when the decision model's calls begin failing, and when a request to reconsider a decision the CEO made while Away was on arrives.
The message says what changed and which tool holds the detail.
It is a controller report, not an owner instruction, and it grants no permission.
At most one wake is outstanding, so changes that happen while a wake is queued or its turn is running arrive together in the next one.
A task is reported in the state it holds when the wake is written, so work that already moved on is not reported.
The cursor and the owed wake are saved in one transaction before the message is queued, and the queue is idempotent by message ID, so a controller restart neither loses a wake nor sends it twice.
A wake never starts a conversation, and changes are not kept for a CEO that is unassigned or has no turn yet.
The cursor starts at the first controller tick after this feature is installed, so earlier history is not reported.
The owner can edit, cancel or send next a queued wake like any other queued message, and a cancelled wake is not sent again.
`GET /v2/portfolio/ceo` reports the owed wake and the reason when the queue refused it; the refused wake is retried every tick.
A plan node is reported as not started, with its recorded reason, when its task or follow-up could not be created, when a claimed task or follow-up was not observed afterwards, and when its reserved identifier already exists.
Such a node is never retried; the CEO proposes corrected work under a new request ID or asks the owner.
A node stopped by the owner or by a plan deadline is not reported.
A question a task's goblin asks the owner directly is reported once, while it is unanswered, and the answer goes to that goblin.
While Away is off, the report says the task waits for the owner.
While Away is on, the question is the CEO's to decide with `goblins_away_decide` and never waits in the owner's inbox.
While Away's switch cannot be read, the question is held, shown to neither, until the owner resets the switch.
Fixture tests cover these rules; no live agent has received a wake.

## Work that waits

Nothing that waits is silent: each layer records why, in a field the owner and the CEO can read.
A plan node that is not claimed yet carries `reason` in `GET /v2/portfolio/plans`, such as its schedule, its dependencies, the task it follows up, the active-task limit of its plan or the machine's session limit.
A session that admission has not started carries `queue_reasons` in `GET /v2/sessions`, such as the concurrency limit or the memory budget.
A task whose current stage waits for such a session copies those messages into `waiting_reason`, shown in `GET /v2/tasks` and cleared when the session starts.
With `portfolio=true`, `goblins_orchestration_current` gives the CEO the same facts: `waiting_reason` on each entry of `work`, and `queued`, the unclaimed plan nodes with their reasons.

## Optional phone gateway

The main controller must remain loopback-only. A separate listener serves a small installable mobile web app for project and task summaries, owner questions, and optional CEO conversations. Enable it behind a trusted HTTPS reverse proxy on a dedicated origin. The operator provisions the proxy, hostname or tunnel.

```sh
goblinsd --state-dir "$HOME/.local/state/goblins-v2" serve \
  --hc /absolute/path/to/hc --ui-dist apps/web/dist \
  --mobile-listen 127.0.0.1:8417 \
  --mobile-origin https://goblins.example.com
```

Configure the proxy to forward only that separate mobile listener and preserve the exact public Host and Origin. Require valid TLS, limit requests, and never log pairing codes, cookies or answer bodies. Do not forward the owner controller or share its token. A paired device may see sensitive task titles, owner questions and answers for granted projects; grant only intended projects. Archived projects are excluded from new requests. In-flight responses may complete before revocation.

From the owner controller's CEO pane, select the intended projects and create a one-time code. To grant access to CEO messages, include the CEO home project and select **Allow CEO conversation** before creating the code. The conversation may include portfolio-wide context. The selected project grants continue to scope task summaries and decision cards.

Use the CLI to manage project-only pairing and revocation.

```sh
goblinsd mobile pair --label "My phone" --project alpha --project beta
goblinsd mobile list
goblinsd mobile revoke DEVICE_ID
```

Open the configured HTTPS origin on the phone and paste the code into the form. The code expires after ten minutes and can be redeemed once. A paired credential expires after 30 days. The controller stores its hash, and the browser sends it as a Secure, HttpOnly, SameSite=Strict cookie. Revocation invalidates subsequent requests. Add the page to the phone home screen if the browser supports it. The PWA caches static assets only and requires a fresh authenticated status request after reconnect.

An authorized phone uses the same CEO queue as Home. For example, **Send next** moves a pending message ahead of other queued work. **Send now** is available on an active, opted-in Pi RPC turn and delivers the instruction at Pi's next supported boundary. Mobile terminal, files, browser and push notifications remain open.

API, database and Chromium fixture tests cover pairing, queue changes and revocation. Live HTTPS proxy and physical iPhone qualification remain open.

## The owner's phone

The owner's phone uses a second listener on 127.0.0.1, set with `POST /v2/phone/setup` and kept in state, which the phone reaches only through Tailscale Serve inside the tailnet.
A request that arrives through Tailscale Funnel is refused.
The owner pairs it with a one-time code from `POST /v2/phone/pairing`, which lasts ten minutes and works once.
The paired phone holds a cookie and a key, and the engine keeps only their hashes.

A paired phone has the owner's reach, not a reduced one.
It can start any command as a session and type into any terminal, and a terminal is the owner's shell.
The routes a phone is denied keep the owner token and pairing off the phone, along with keys, secrets and engine setup; they are not what limits a stolen phone.
What limits a stolen phone is its expiry, revocation and the tailnet.
A pairing ends 30 days after it was made, or after 7 days in which the phone sent nothing, and the event streams and terminal sockets it holds end at those times too.
Revoking it with `POST /v2/phone/devices/{id}/revoke` refuses its next request and ends its open streams and sockets.
Only a device inside the owner's tailnet can reach the listener at all.

Revocation does not stop the sessions the phone started.
The phone's entry in `GET /v2/phone` and the revoke reply list the sessions it started that have not finished, so the owner can stop them himself.

## Gateway qualification

The Mobile HTTPS and WebKit workflow exercises the real compiled Rust gateway through an isolated self-signed HTTPS proxy using Playwright WebKit's iPhone 13 emulation. It checks actual secure HttpOnly pairing cookies, one-time code use, project scoping, durable owner decisions, restart and revocation. The workflow records its actual source commit and captures the rendered phone screen. This is not production TLS, physical iPhone installation, Safari push, or live-provider qualification.

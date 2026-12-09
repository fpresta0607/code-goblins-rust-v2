# V1 skill migration inventory

Original source: [Code Goblins V1, c6c3449](https://github.com/fpresta0607/code-goblins/tree/c6c3449e321b7509906d52c9c83b48bb6b7c21e8). Retain the original MIT attribution and notices. The following are V2 adaptations, not a copied V1 runtime, and confer no authority.

## CEO-only guidance

The assigned CEO can call `goblins_ceo_playbook` with no arguments to list procedures or with `topic` to read a single procedure. It uses the existing scoped MCP bridge and durable CEO binding. Unknown topics, ordinary workers and read-only scopes are refused. Reopening Home does not send another startup prompt.

| V1 skill | V2 location |
|---|---|
| ceo-afk | CEO playbook |
| ceo-authentication | CEO playbook |
| ceo-decisions | CEO playbook |
| ceo-delivery | CEO playbook |
| ceo-dispatch | CEO playbook |
| ceo-home | CEO playbook |
| ceo-root-issues | CEO playbook |
| ceo-services | CEO playbook |
| ceo-supervision | CEO playbook |
| ceo-worktrees | CEO playbook |
| lavish | CEO playbook; native rich chat and Command Center replace the former external review surface |

The procedures direct the CEO to existing tools and explicit authority boundaries.
They do not implement root issue pickup, shared-service reservations, or any other missing runtime behavior.
They are versioned with the application source.
Away, V1's AFK mode, is enforced by the controller rather than by its procedure: who may switch it, what the CEO may decide while it is on, and the return report are checked in the engine, and `ceo-afk` tells the CEO how to use it.
The controller queues CEO wakes itself, as [portfolio graphs](portfolio-and-mobile.md) describes, and the supervision and dispatch procedures say what a wake is and what to do with one.

## Worker guidance

| V1 skill | V2 location |
|---|---|
| smart-routing | v2-smart-routing |
| stow | v2-context-stow |
| project-check | built-in project-check |
| self-review | v2-self-review and built-in implementation hygiene |
| design-method | v2-design-method |
| reverse-engineer-site | v2-reverse-engineer-site |
| step-card | v2-owner-step |

The optional [worker skill pack](../examples/v2-skill-pack.json) also includes delegation and delivery-readiness guidance. Import it explicitly using the [dispatch policy importer](dispatch-policy.md), select only relevant skills per task, and preserve frozen hashes. Do not load the entire pack by default or automatically install third-party connectors.

## Qualification boundary

All 18 V1 skill names are mapped to V2 guidance or built-in behavior, but this is not full V1 operational parity. The source tests exercise topic discovery and scope checks; independent review, real ACP and native harness runs, migration of original private rulings and memory, and the actual runtime acceptance scenarios remain required. No production acceptance gate is closed by this inventory alone.

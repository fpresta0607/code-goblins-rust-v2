# Arcade Workshop implementation

This branch integrates the owner-approved design contract, original V1 font assets and skill with the native desktop candidate. The initial components are PixelGoblin, CrewSessionRow, the role/identity resolver, the compact searchable launcher, the optional Live crew pane and the appearance preference. Role and scope are derived from controller CEO/task/chat records; failed refreshes do not animate or report current activity. Neutral sessions use a dedicated portrait from the new pixel crew atlas. Opening a conversation only binds a view or performs existing scope-aware navigation.

Reference decisions: the existing design contract's Claude/Bolt split workspace and browser-new-tab reference informed the compact centered picker and progressively disclosed tools. The existing FlexLayout and original atlas remain; no new UI framework, motion runtime or downloaded logo. Nunito and JetBrains Mono provenance is in web NOTICE; both licenses are included in packages. Context7 was previously consulted for pinned FlexLayout docking APIs; this pass uses existing Actions and model methods, not new library behavior. Official provider marks, global cross-project layout, full AG-UI subscription transport and virtualization, registry distribution, native platform and independent review remain open.

Run the normal locked source, browser, Linux release, native desktop and WebKit mobile workflows. The browser fixture tests appearance, exact existing actions, crew search and launcher filtering; screenshots must be captured from the actual qualified revision. No fixture establishes a real authenticated provider, physical phone, production signing or full design compliance.

Same-controller, same-chat, same-turn views now share one read-only cursor observation. Last-view close aborts its reads (not the runtime); settled history stops polling and reopening replays from zero. The last 30 turns render initially, with older history available in explicit batches. This is shared bounded-view journal observation, not full AG-UI streaming compliance or list virtualization. Unit tests exercise observer sharing, close/reopen and state transitions.


## Full-bleed CEO workspace

The default open tile is the assigned CEO conversation when the controller reports the exact project and chat binding.
The default project arrangement without a CEO uses three independent tiles.
Add Tile creates an independent split when the focused tile has room, while the layout menu supports intentional stacking.
Project layouts keep their original IDs.

The browser fixture captures the CEO as the main desktop agent, then opens Board and Terminal beside it using normal layout controls.
The same fixture captures the focused phone layout and checks that startup never sends a turn.

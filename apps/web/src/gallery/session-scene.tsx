import { useState } from "react";
import { Goblin } from "../ui/goblin";
import { GoblinMeta } from "../ui/goblin-meta";
import { Tile } from "../ui/tile";
import { ActionRow } from "../ui/stream/action-row";
import { BarList } from "../ui/stream/bar-list";
import { ConnectorRow } from "../ui/stream/connector-row";
import { DiffCounts } from "../ui/stream/diff-counts";
import { FoldLine } from "../ui/stream/fold-line";
import { MessageFoot } from "../ui/stream/message-foot";
import { ShellBlock } from "../ui/stream/shell-block";
import { ShowPicture } from "../ui/stream/show-picture";
import { StatGroup } from "../ui/stream/stat-group";
import { Stream } from "../ui/stream/stream";
import { UserMessage } from "../ui/stream/user-message";
import { WorkingLine } from "../ui/stream/working-line";
import { Wall } from "../ui/wall";
import { StreamNote } from "../shell/stream-note";
import { AppWindow } from "./app-window";
import { ComposerFixture } from "./composer-fixture";
import { CrewSidebar } from "./crew-sidebar";
import { noop } from "./fixtures";
import samplePage from "./sample-page.jpg";

const FINISHED_AT = Date.UTC(2026, 11, 8, 21, 40);

const SHELL_LINES = [
  { text: "running 14 tests" },
  { text: "test login::renews_expired_session ...", result: "ok" },
  { text: "test login::rejects_bad_password ...", result: "ok" },
  { text: "test login::keeps_old_order ...", result: "FAILED", isFailure: true },
] as const;

export function SessionScene() {
  const [openActions, setOpenActions] = useState<ReadonlySet<string>>(new Set(["run"]));
  const toggleAction = (id: string) =>
    setOpenActions((current) => {
      const next = new Set(current);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  return (
    <AppWindow title="Dig in" isTall>
      <CrewSidebar openIds={["ceo", "login"]} commandCenterCount={1} ceo={{ id: "ceo", persona: "ceo", state: "waiting", title: "CEO", detail: "all projects" }} />
      <div className="relative isolate grid grid-work min-h-0 min-w-0">
        <div className="relative isolate grid grid-chat min-h-0 min-w-0">
          <Wall scene="working" isVeiled />
          <Stream>
            <UserMessage>Fix the failing login tests on atlas, then open a pull request.</UserMessage>
            <p className="max-w-measure">On it. Pip has the fix and Moss will check the patch before anything merges.</p>
            <FoldLine hasMark label="3 actions" onClick={noop} />
            <p className="max-w-measure">
              Pip found the cause: the session token refreshes after it has already expired. Moss also finished the checkout review, and it needs your call.
            </p>
            <MessageFoot persona="ceo" speaker="CEO" finishedAtMs={FINISHED_AT} onCopy={noop} />
            <StreamNote icon="inbox" text="Plan: Checkout review" note="Waits in the Command Center" />
          </Stream>
          <div className="px-6 pb-6">
            <ComposerFixture variant="dock" initialMode="ask" placeholder="Tell the CEO" />
          </div>
        </div>
        <div className="grid min-h-0 min-w-0 border-l border-divider">
          <Tile
            data-feature="goblin"
            lead={<Goblin persona="builder" state="working" size="sm" />}
            name="Login tests"
            detail={<GoblinMeta goblinName="Pip" repository="atlas" harness="codex" />}
            onNewTile={noop}
            onClose={noop}
            footer={
              <div className="px-4 pb-4">
                <ComposerFixture variant="dock" initialMode="ask" placeholder="Message Pip" />
              </div>
            }
          >
            <Stream isDense>
              <p className="max-w-measure">The refresh timer starts after the token has expired, so the first request of a new session fails.</p>
              <FoldLine icon="spark" label="Thought 6s" onClick={noop} />
              <div className="grid gap-1">
                <ConnectorRow provider="github" name="GitHub" tool="Search issues" duration="0.8s" onOpen={noop} />
                <ActionRow icon="file" verb="Read" target="src/auth/session.rs" isOpen={openActions.has("read")} onToggle={() => toggleAction("read")} />
                <ActionRow
                  icon="edit"
                  verb="Edit"
                  target="src/auth/session.rs"
                  note={<DiffCounts added={9} removed={2} />}
                  isOpen={openActions.has("edit")}
                  onToggle={() => toggleAction("edit")}
                />
                <ActionRow
                  icon="terminal"
                  verb="Run"
                  target="cargo test login"
                  note="3.4s"
                  isOpen={openActions.has("run")}
                  onToggle={() => toggleAction("run")}
                >
                  <ShellBlock command="cargo test login" lines={SHELL_LINES} hiddenLineCount={38} onShowRest={noop} />
                </ActionRow>
                <ActionRow
                  icon="edit"
                  verb="Edit"
                  target="tests/login.rs"
                  note={<DiffCounts added={4} removed={1} />}
                  isOpen={openActions.has("tests")}
                  onToggle={() => toggleAction("tests")}
                />
              </div>
              <p className="max-w-measure">One test still assumed the old order. I fixed it and ran the suite again.</p>
              <StatGroup
                stats={[
                  { value: "14", label: "tests passed", tone: "working" },
                  { value: "0", label: "failed" },
                  { value: "3", label: "files changed" },
                ]}
              />
              <BarList
                label="Suite time in seconds: before 41, after 12"
                bars={[
                  { label: "before", value: "41s", ratio: 1, isMuted: true },
                  { label: "after", value: "12s", ratio: 0.29 },
                ]}
              />
              <ShowPicture url={samplePage} alt="login-after.png" width={800} height={500} label="login-after.png" onOpen={noop} />
              <p className="max-w-measure">
                Sign-in survives an expired session now. Handing the patch to Moss.
              </p>
              <WorkingLine phase={{ kind: "working", word: "Forging" }} />
            </Stream>
          </Tile>
        </div>
      </div>
    </AppWindow>
  );
}

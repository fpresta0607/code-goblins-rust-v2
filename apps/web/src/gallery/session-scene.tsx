import { useState } from "react";
import { Composer } from "../ui/composer";
import { Goblin } from "../ui/goblin";
import { GoblinMeta } from "../ui/goblin-meta";
import { Keycap } from "../ui/keycap";
import { Tile } from "../ui/tile";
import { TileInput } from "../ui/tile-input";
import { ActionRow } from "../ui/stream/action-row";
import { BarList } from "../ui/stream/bar-list";
import { ConnectorRow } from "../ui/stream/connector-row";
import { DiffCounts } from "../ui/stream/diff-counts";
import { FoldLine } from "../ui/stream/fold-line";
import { Picture } from "../ui/stream/picture";
import { ShellBlock } from "../ui/stream/shell-block";
import { StatGroup } from "../ui/stream/stat-group";
import { Stream } from "../ui/stream/stream";
import { UserMessage } from "../ui/stream/user-message";
import { WorkingLine } from "../ui/stream/working-line";
import { AppWindow } from "./app-window";
import { CrewSidebar } from "./crew-sidebar";
import { noop } from "./fixtures";
import { PageSample } from "./page-sample";

const SHELL_LINES = [
  { text: "running 14 tests" },
  { text: "test login::renews_expired_session ...", result: "ok" },
  { text: "test login::rejects_bad_password ...", result: "ok" },
  { text: "test login::keeps_old_order ...", result: "FAILED", isFailure: true },
] as const;

export function SessionScene() {
  const [chatDraft, setChatDraft] = useState("");
  const [tileDraft, setTileDraft] = useState("");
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
      <div className="grid grid-work min-h-0 min-w-0">
        <div className="wall-chat grid grid-chat min-h-0 min-w-0">
          <Stream>
            <UserMessage>Fix the failing login tests on atlas, then open a pull request.</UserMessage>
            <p className="max-w-measure">On it. Pip has the fix and Moss will check the patch before anything merges.</p>
            <FoldLine hasMark label="3 actions" onClick={noop} />
            <p className="max-w-measure">
              Pip found the cause: the session token refreshes after it has already expired. Moss also finished the checkout review, and it needs your call.
            </p>
            <div>
              <Keycap icon="inbox" count={1} onClick={noop}>
                Command Center
              </Keycap>
            </div>
          </Stream>
          <div className="px-6 pb-6">
            <Composer
              variant="dock"
              draft={chatDraft}
              placeholder="Tell the CEO"
              harness="claude"
              model={{ value: "Opus 5.5", effort: "high", onPick: noop }}
              onDraftChange={setChatDraft}
              onAttach={noop}
              onDictate={noop}
              onSend={noop}
            />
          </div>
        </div>
        <div className="grid min-h-0 min-w-0 border-l border-divider bg-divider">
          <Tile
            lead={<Goblin persona="builder" state="working" size="sm" />}
            name="Login tests"
            detail={<GoblinMeta goblinName="Pip" repository="atlas" harness="codex" />}
            onNewTile={noop}
            onClose={noop}
            footer={
              <TileInput draft={tileDraft} placeholder="Message Pip" onDraftChange={setTileDraft} onAttach={noop} onPause={noop} onSend={noop} />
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
              <Picture caption="login-after.png" onOpen={noop}>
                <PageSample />
              </Picture>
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

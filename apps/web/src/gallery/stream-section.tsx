import { useState } from "react";
import { ActionRow } from "../ui/stream/action-row";
import { BarList } from "../ui/stream/bar-list";
import { DiffCounts } from "../ui/stream/diff-counts";
import { FoldLine } from "../ui/stream/fold-line";
import { ConnectorRow } from "../ui/stream/connector-row";
import { HelperRow } from "../ui/stream/helper-row";
import { MessageFoot } from "../ui/stream/message-foot";
import { Drawing } from "../ui/stream/drawing";
import { PlanCard } from "../ui/stream/plan-card";
import { Receipt } from "../ui/stream/receipt";
import { WorkingLine } from "../ui/stream/working-line";
import { ShellBlock } from "../ui/stream/shell-block";
import { ShowPicture } from "../ui/stream/show-picture";
import { StatGroup } from "../ui/stream/stat-group";
import { Stream } from "../ui/stream/stream";
import { UserMessage } from "../ui/stream/user-message";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GoblinActivitiesFixture } from "./goblin-activities-fixture";
import { GallerySection } from "./gallery-section";
import samplePage from "./sample-page.jpg";
import { ShowsFixture } from "./shows-fixture";

const FINISHED_AT = Date.UTC(2026, 11, 8, 21, 40);
const TEXT_STEPS = [
  { zoom: -1, name: "Smaller" },
  { zoom: 0, name: "Usual" },
  { zoom: 1, name: "Larger" },
  { zoom: 2, name: "Largest" },
] as const;

export function StreamSection() {
  const [isRunOpen, setIsRunOpen] = useState(true);
  const [isEditOpen, setIsEditOpen] = useState(false);
  return (
    <GallerySection id="stream" title="Stream">
      <GalleryGroup title="Message">
        <UserMessage>Fix the failing login tests on atlas.</UserMessage>
      </GalleryGroup>

      <GalleryGroup title="Message foot: the CEO's and a goblin's finished message">
        <div className="grid max-w-composer gap-3">
          <p className="max-w-measure">Pip found the cause: the session token refreshes after it has already expired.</p>
          <MessageFoot persona="ceo" speaker="CEO" finishedAtMs={FINISHED_AT} onCopy={noop} />
          <p className="max-w-measure">One test still assumed the old order. I fixed it and ran the suite again.</p>
          <MessageFoot persona="builder" speaker="Pip" finishedAtMs={FINISHED_AT + 4 * 60_000} onCopy={noop} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Text size: each step of Ctrl Plus and Ctrl Minus, in the CEO's column and in a goblin's tile">
        <div className="grid gap-4">
          {TEXT_STEPS.map((step) => (
            <div key={step.zoom} data-text-zoom={step.zoom === 0 ? undefined : step.zoom} className="grid gap-2">
              <p className="text-xs text-muted">{step.name}</p>
              <div className="grid gap-4 rounded-surface ring-1 ring-divider xl:grid-cols-2">
                <Stream>
                  <p className="max-w-measure">Pip found the cause: the session token refreshes after it has already expired.</p>
                </Stream>
                <Stream isDense>
                  <p className="max-w-measure">One test still assumed the old order. I fixed it and ran the suite again.</p>
                </Stream>
              </div>
            </div>
          ))}
        </div>
      </GalleryGroup>

      <GalleryGroup title="Action rows">
        <div className="grid max-w-composer gap-1">
          <ActionRow icon="file" verb="Read" target="src/auth/session.rs" onToggle={noop} />
          <ActionRow
            icon="edit"
            verb="Edit"
            target="src/auth/session.rs"
            note={<DiffCounts added={9} removed={2} />}
            isOpen={isEditOpen}
            onToggle={() => setIsEditOpen((current) => !current)}
          >
            <ShellBlock command="git diff src/auth/session.rs" lines={[{ text: "1 file changed" }]} />
          </ActionRow>
          <ActionRow
            icon="terminal"
            verb="Run"
            target="cargo test login"
            note="3.4s"
            isOpen={isRunOpen}
            onToggle={() => setIsRunOpen((current) => !current)}
          >
            <ShellBlock
              command="cargo test login"
              lines={[
                { text: "running 14 tests" },
                { text: "test login::renews_expired_session ...", result: "ok" },
                { text: "test login::keeps_old_order ...", result: "FAILED", isFailure: true },
              ]}
              hiddenLineCount={38}
              onShowRest={noop}
            />
          </ActionRow>
        </div>
      </GalleryGroup>

      <GalleryGroup title="Connectors and helpers">
        <div className="grid max-w-composer gap-1">
          <ConnectorRow provider="supabase" name="Supabase" tool="List projects" duration="0.4s" onOpen={noop} />
          <ConnectorRow provider="vercel" name="Vercel" tool="Get deployment" duration="1.2s" onOpen={noop} />
          <ConnectorRow provider="context7" name="Context7" tool="Query docs" duration="2.0s" onOpen={noop} />
          <ConnectorRow provider="github" name="GitHub" tool="Search issues" duration="0.8s" onOpen={noop} />
          <HelperRow persona="general" state="working" name="Scout" task="Find tests that assume the old order" onOpen={noop} />
          <HelperRow persona="tester" state="done" name="Fig" task="Run the full suite" onOpen={noop} />
          <HelperRow persona="debugger" state="failed" name="Bug" task="Reproduce the failure" onOpen={noop} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Rows with nothing to open, and a failed call">
        <div className="grid max-w-composer gap-1">
          <ActionRow icon="terminal" verb="Run" target="cargo test login" note="3.4s" />
          <ConnectorRow provider="github" name="GitHub" tool="Search issues" duration="0.8s" />
          <ConnectorRow isFailed provider="vercel" name="Vercel" tool="Get deployment" duration="1.2s" />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Working line">
        <div className="grid gap-1">
          <WorkingLine phase={{ kind: "working", word: "Brewing" }} />
          <WorkingLine phase={{ kind: "working", word: "Reading" }} activity="reading" />
          <WorkingLine phase={{ kind: "working", word: "Running" }} activity="running" />
          <WorkingLine phase={{ kind: "working", word: "Searching" }} activity="searching" />
          <WorkingLine phase={{ kind: "working", word: "Waiting" }} activity="waiting" />
          <WorkingLine phase={{ kind: "working", word: "Reading the login tests" }} activity="reading" />
          <WorkingLine phase={{ kind: "compacting" }} />
          <WorkingLine phase={{ kind: "retrying", attempt: 2, limit: 5, reason: "rate limited" }} />
          <WorkingLine phase={{ kind: "stopping" }} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Working goblin: eight activities, large and small">
        <GoblinActivitiesFixture />
      </GalleryGroup>

      <GalleryGroup title="Working goblin: the still of each activity">
        <GoblinActivitiesFixture isStill />
      </GalleryGroup>

      <GalleryGroup title="Plan">
        <PlanCard
          title="Plan"
          steps={[
            { label: "Reproduce the failure", status: "done" },
            { label: "Move the refresh ahead of expiry", status: "done" },
            { label: "Fix the stale test", status: "done" },
            { label: "Run the full suite", status: "current" },
            { label: "Hand the patch to Moss", status: "pending" },
          ]}
        />
      </GalleryGroup>

      <GalleryGroup title="Receipt">
        <div className="max-w-composer">
          <Receipt
            title="quest complete"
            lines={[
              { label: "checkout review", value: "212 passed", isGood: true },
              { label: "reviewed by", value: "Moss" },
              { label: "merged into", value: "main" },
            ]}
          />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Fold lines">
        <div className="flex flex-wrap items-center gap-6">
          <FoldLine hasMark label="3 actions" onClick={noop} />
          <FoldLine icon="spark" label="Thought 6s" onClick={noop} />
          <FoldLine label="38 more lines" onClick={noop} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Numbers and bars">
        <div className="grid grid-cols-1 gap-4">
          <StatGroup
            stats={[
              { value: "14", label: "tests passed", tone: "working" },
              { value: "1", label: "needs you", tone: "waiting" },
              { value: "2", label: "failed", tone: "danger" },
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
        </div>
      </GalleryGroup>

      <GalleryGroup title="Picture">
        <ShowPicture url={samplePage} alt="login-after.png" width={800} height={500} label="login-after.png" onOpen={noop} />
      </GalleryGroup>

      <GalleryGroup title="Drawing: each tone">
        <Drawing
          label="Login flow sketch"
          strokes={[
            { tone: "muted", points: [{ x: 8, y: 20 }, { x: 92, y: 20 }, { x: 92, y: 80 }, { x: 8, y: 80 }, { x: 8, y: 20 }] },
            { tone: "accent", points: [{ x: 20, y: 64 }, { x: 40, y: 40 }, { x: 60, y: 52 }, { x: 80, y: 30 }] },
            { tone: "warning", points: [{ x: 80, y: 30 }, { x: 88, y: 12 }] },
          ]}
        />
      </GalleryGroup>

      <GalleryGroup title="Shows: a picture, a before and after, a diagram drawn and as a picture, a chart, a change, a route, a picture on its way, a goblin no longer listed, and a folded run">
        <ShowsFixture />
      </GalleryGroup>
    </GallerySection>
  );
}

import { ReviewCard } from "../ui/cards/review-card";
import { RunCard } from "../ui/cards/run-card";
import { SetupAgentsCard } from "../ui/cards/setup-agents-card";
import { ready } from "../ui/loadable";
import { BarList } from "../ui/stream/bar-list";
import { AwayCardFixture } from "./away-card-fixture";
import { AWAY_FACTS, AWAY_QUIET_FACTS, AWAY_QUIET_STATS, AWAY_STATS, REVIEW_FACTS, RUN_FACTS, SETUP_AGENTS } from "./card-fixtures";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";
import { PageSample } from "./page-sample";
import { QuestionCardFixture } from "./question-card-fixture";
import { SetupCeoFixture } from "./setup-ceo-fixture";
import { SetupProjectsFixture } from "./setup-projects-fixture";
import { SetupStates } from "./setup-states";
import { StepCardFixture } from "./step-card-fixture";

export function CardsSection() {
  return (
    <GallerySection id="cards" title="Cards">
      <GalleryGroup title="Question, command and sign-in step">
        <div className="wall-tile grid grid-cols-2 items-start gap-6 rounded-surface p-6 ring-1 ring-divider">
          <QuestionCardFixture />
          <div className="grid gap-6">
            <RunCard persona="operations" asker="Rook asks you to run this" command="npm run migrate -- --env staging" facts={RUN_FACTS} onCopy={noop} onSkip={noop} onRun={noop} />
            <StepCardFixture kind="sign-in" />
            <StepCardFixture kind="key" />
          </div>
        </div>
      </GalleryGroup>

      <GalleryGroup title="Question with no answer yet">
        <div className="wall-tile grid grid-cols-2 items-start gap-6 rounded-surface p-6 ring-1 ring-divider">
          <QuestionCardFixture initialSelectedId={null} />
          <QuestionCardFixture initialSelectedId="other" />
        </div>
      </GalleryGroup>

      <GalleryGroup title="A lone question with its evidence, and a command in a stack">
        <div className="wall-tile grid grid-cols-2 items-start gap-6 rounded-surface p-6 ring-1 ring-divider">
          <QuestionCardFixture
            total={1}
            evidence={
              <BarList
                label="Checkout test runs: 11 passed, 1 failed"
                bars={[
                  { label: "passed", value: "11", ratio: 1 },
                  { label: "failed", value: "1", ratio: 0.09, isMuted: true },
                ]}
              />
            }
          />
          <RunCard
            persona="operations"
            asker="Rook asks you to run this"
            command="npm run migrate -- --env staging"
            facts={RUN_FACTS}
            pager={{ position: 1, total: 4, onPositionChange: noop }}
            onCopy={noop}
            onSkip={noop}
            onRun={noop}
          />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Review and recap">
        <div className="wall-tile grid grid-cols-2 items-start gap-6 rounded-surface p-6 ring-1 ring-divider">
          <ReviewCard
            persona="reviewer"
            asker="Moss reviewed Login tests"
            facts={REVIEW_FACTS}
            picture={<PageSample />}
            pictureCaption="login-after.png"
            onOpenPicture={noop}
            onOpenChanges={noop}
            onSendBack={noop}
            onMerge={noop}
          />
          <AwayCardFixture stats={AWAY_STATS} facts={AWAY_FACTS} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="The return report: a quiet stretch after a reset, and the full report with one decision changed and one change refused">
        <div className="wall-tile grid grid-cols-2 items-start gap-6 rounded-surface p-6 ring-1 ring-divider">
          <AwayCardFixture stats={AWAY_QUIET_STATS} facts={AWAY_QUIET_FACTS} />
          <AwayCardFixture
            stats={AWAY_STATS}
            facts={AWAY_FACTS}
            isInitiallyOpen
            initiallyChanged={new Map([[4, "Use v1 until the readers move"]])}
            failure={{ seq: 6, message: "this decision was already changed with other words" }}
          />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Setup">
        <div className="wall-tile grid grid-cols-2 items-start gap-6 rounded-surface p-6 ring-1 ring-divider">
          <div className="col-span-2">
            <SetupAgentsCard agents={ready(SETUP_AGENTS)} onAct={noop} onContinue={noop} />
          </div>
          <SetupProjectsFixture initialId="atlas" />
          <SetupCeoFixture />
        </div>
      </GalleryGroup>
      <SetupStates />
    </GallerySection>
  );
}

import checkoutAfter from "../assets/shows/checkout-after.jpg";
import checkoutBefore from "../assets/shows/checkout-before.png";
import loginMockup from "../assets/shows/login-mockup.png";
import { diagramFlow } from "../shell/diagram-flow";
import { BarList } from "../ui/stream/bar-list";
import { FlowDiagram } from "../ui/stream/flow-diagram";
import { Show } from "../ui/stream/show";
import { ShowChange } from "../ui/stream/show-change";
import { ShowExplain } from "../ui/stream/show-explain";
import { ShowPair } from "../ui/stream/show-pair";
import { ShowPicture } from "../ui/stream/show-picture";
import { ShowProgress } from "../ui/stream/show-progress";
import { StatGroup } from "../ui/stream/stat-group";
import { noop } from "./fixtures";

const RETRY_FLOW = diagramFlow({
  version: 1,
  kind: "diagram",
  title: "Retry table",
  nodes: [
    { id: "charge", label: "Failed charge", x: 0, y: 0 },
    { id: "table", label: "Retry table on disk", x: 50, y: 0 },
    { id: "retry", label: "Try again", x: 100, y: 0 },
    { id: "restart", label: "Server restart", x: 50, y: 100 },
  ],
  edges: [
    { from: "charge", to: "table" },
    { from: "table", to: "retry" },
    { from: "restart", to: "table" },
  ],
});

const LOGIN_FLOW = diagramFlow({
  version: 1,
  kind: "diagram",
  title: "Login refresh",
  nodes: [
    { id: "browser", label: "Browser", x: 0, y: 0 },
    { id: "session", label: "Session", x: 50, y: 0 },
    { id: "tokens", label: "Token store", x: 100, y: 0 },
    { id: "timer", label: "Refresh timer", x: 50, y: 100 },
  ],
  edges: [
    { from: "browser", to: "session" },
    { from: "session", to: "tokens" },
    { from: "session", to: "timer" },
  ],
});

const RETRY_TEACHING =
  "A retry table is a list the app keeps of payments that failed and should be tried again. It used to live only in the server's memory, so a restart wiped it and those customers were never charged or told.\nNow it is saved on disk, so a restart only pauses the retries. For you this means no order is silently lost after a deploy.";

export function ShowsFixture() {
  return (
    <div className="grid max-w-composer grid-cols-1 gap-4">
      <Show label="Pip: The sign-in page with the new error state" line="Pip finished the sign-in page. People now see what went wrong instead of a blank screen." persona="builder" goblinName="Pip" quest="Login timeout fix" caption="The sign-in page with the new error state" onOpenGoblin={noop} onExplain={noop}>
        <ShowPicture url={loginMockup} alt="The sign-in page with the new error state" width={640} height={400} onOpen={noop} />
      </Show>
      <Show label="Rollo: The retry banner replaces the 502 on checkout" line="Rollo fixed checkout. Where customers used to hit a 502 they now see the retry banner, and their cart is kept." persona="builder" goblinName="Rollo" quest="Checkout retry" caption="The retry banner replaces the 502 on checkout" onOpenGoblin={noop} onExplain={noop}>
        <ShowPair
          before={<ShowPicture url={checkoutBefore} alt="Checkout before the fix" width={520} height={360} label="Before" onOpen={noop} />}
          after={<ShowPicture url={checkoutAfter} alt="Checkout after the fix" width={520} height={360} label="After" onOpen={noop} />}
        />
      </Show>
      <Show label="Fern: Why the retry table must survive a restart" line="Fern wrote down why the retry table moved to disk, because it decides whether a deploy can lose an order." persona="tester" goblinName="Fern" quest="Checkout retry" caption={null} onOpenGoblin={noop} onExplain={noop}>
        <ShowExplain title="Why the retry table must survive a restart" body={RETRY_TEACHING}>
          <FlowDiagram label="Retry table, Failed charge to Retry table on disk, Retry table on disk to Try again, Server restart to Retry table on disk" nodes={RETRY_FLOW.nodes} links={RETRY_FLOW.links} />
        </ShowExplain>
      </Show>
      <Show label="Pip: The login refresh, drawn from the code" line="Pip drew how sign-in refreshes, so you can see where the timeout came from." persona="builder" goblinName="Pip" quest="Login timeout fix" caption="The login refresh, drawn from the code" onOpenGoblin={noop} onExplain={noop}>
        <FlowDiagram label="Login refresh, Browser to Session, Session to Token store, Session to Refresh timer" nodes={LOGIN_FLOW.nodes} links={LOGIN_FLOW.links} />
      </Show>
      <Show label="Fern: The suite now runs in 12 seconds" line="Fern cut the test suite from 41 to 12 seconds, so every goblin hears back three times sooner." persona="tester" goblinName="Fern" quest="Export speed" caption="The suite now runs in 12 seconds" onOpenGoblin={noop} onExplain={noop}>
        <BarList
          label="Suite time, s"
          bars={[
            { label: "before", value: "41 s", ratio: 1 },
            { label: "after", value: "12 s", ratio: 12 / 41 },
          ]}
        />
      </Show>
      <Show label="Fern: Exports after streaming the rows" line="Exports take a third of the time now that Fern streams the rows." persona="tester" goblinName="Fern" quest="Export speed" caption="Exports after streaming the rows" onOpenGoblin={noop} onExplain={noop}>
        <StatGroup
          stats={[
            { value: "4.1s", label: "median export", tone: "working" },
            { value: "12.6s", label: "before" },
            { value: "1,284", label: "exports" },
          ]}
        />
      </Show>
      <Show label="Moss: Unit tests passed" line={null} persona="reviewer" goblinName="Moss" quest="Session cleanup" caption={null} onOpenGoblin={noop} onExplain={noop}>
        <ShowProgress stepsDone={3} stepsTotal={5} stage="Review" happened="Unit tests passed" next="Moss reviews the change" />
      </Show>
      <Show label="Pip: Refresh now starts a minute before the token expires" line={null} persona="builder" goblinName="Pip" quest="Login timeout fix" caption="Refresh now starts a minute before the token expires" onOpenGoblin={noop} onExplain={noop}>
        <ShowChange
          path="src/auth/session.rs"
          added={2}
          removed={1}
          rows={[
            { tone: "context", text: "pub fn new(token: Token) -> Self {" },
            { tone: "remove", text: "    let refresh_at = token.expiry();" },
            { tone: "add", text: "    let refresh_at = token.expiry().saturating_sub(60);" },
            { tone: "context", text: "    Self { token, refresh_at }" },
          ]}
          onOpen={noop}
        />
      </Show>
      <Show label="Moss: Kept the sessions table and added one column instead of a new table" line="Moss kept the sessions table and added one column. A new table would have meant a migration on every install." persona="reviewer" goblinName="Moss" quest="Session cleanup" caption="Kept the sessions table and added one column instead of a new table" onOpenGoblin={noop} onExplain={noop} />
      <Show label="Pip: The sign-in page, still on its way" line="Pip has a new sign-in page for you, it is still on its way." persona="builder" goblinName="Pip" quest="Login timeout fix" caption="The sign-in page, still on its way" onOpenGoblin={noop} onExplain={noop}>
        <ShowPicture url={null} alt="The sign-in page" width={640} height={400} isLoading />
      </Show>
      <Show label="Wren: A goblin the crew no longer lists" line="A goblin who has since left showed this checkout page." persona="general" goblinName="Wren" quest={null} caption="A goblin the crew no longer lists" onExplain={noop}>
        <ShowPicture url={checkoutBefore} alt="Checkout before the fix" width={520} height={360} />
      </Show>
    </div>
  );
}

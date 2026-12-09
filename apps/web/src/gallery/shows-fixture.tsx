import checkoutAfter from "../assets/shows/checkout-after.png";
import checkoutBefore from "../assets/shows/checkout-before.png";
import retryMap from "../assets/shows/checkout-retry-map.png";
import exportDashboard from "../assets/shows/export-dashboard.jpg";
import loginMockup from "../assets/shows/login-mockup.png";
import { diagramFlow } from "../shell/diagram-flow";
import { FlowDiagram } from "../ui/cards/flow-diagram";
import { BarList } from "../ui/stream/bar-list";
import { FoldLine } from "../ui/stream/fold-line";
import { Show } from "../ui/stream/show";
import { ShowChange } from "../ui/stream/show-change";
import { ShowPair } from "../ui/stream/show-pair";
import { ShowPicture } from "../ui/stream/show-picture";
import { noop } from "./fixtures";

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

export function ShowsFixture() {
  return (
    <div className="grid max-w-composer grid-cols-1 gap-4">
      <Show line="Look at this, Overlord." persona="builder" goblinName="Pip" quest="Login timeout fix" caption="The sign-in page with the new error state" onOpenGoblin={noop}>
        <ShowPicture url={loginMockup} alt="The sign-in page with the new error state" width={640} height={400} onOpen={noop} />
      </Show>
      <Show line="Before and after, fresh from the workshop." persona="reviewer" goblinName="Rollo" quest="Checkout retry" caption="The retry banner replaces the 502 on checkout" onOpenGoblin={noop}>
        <ShowPair
          before={<ShowPicture url={checkoutBefore} alt="Checkout before the fix" width={520} height={360} label="Before" onOpen={noop} />}
          after={<ShowPicture url={checkoutAfter} alt="Checkout after the fix" width={520} height={360} label="After" onOpen={noop} />}
        />
      </Show>
      <Show line="Here is how it fits together." persona="builder" goblinName="Pip" quest="Login timeout fix" caption="The login refresh, drawn from the code" onOpenGoblin={noop}>
        <FlowDiagram label="Login refresh, Browser to Session, Session to Token store, Session to Refresh timer" nodes={LOGIN_FLOW.nodes} links={LOGIN_FLOW.links} />
      </Show>
      <Show line="Here is how it fits together." persona="reviewer" goblinName="Rollo" quest="Checkout retry" caption="How a failed charge now reaches support" onOpenGoblin={noop}>
        <ShowPicture url={retryMap} alt="How a failed charge now reaches support" width={720} height={400} onOpen={noop} />
      </Show>
      <Show line="The numbers moved." persona="tester" goblinName="Fern" quest="Export speed" caption="The suite now runs in 12 seconds" onOpenGoblin={noop}>
        <BarList
          label="Suite time, s"
          bars={[
            { label: "before", value: "41 s", ratio: 1 },
            { label: "after", value: "12 s", ratio: 12 / 41 },
          ]}
        />
      </Show>
      <Show line="A change worth a look." persona="builder" goblinName="Pip" quest="Login timeout fix" caption="Refresh now starts a minute before the token expires" onOpenGoblin={noop}>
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
      <Show line="A goblin chose a route." persona="reviewer" goblinName="Moss" quest="Checkout retry" caption="Kept the sessions table and added one column instead of a new table" onOpenGoblin={noop} />
      <Show line="Look at this, Overlord." persona="tester" goblinName="Fern" quest="Export speed" caption="The export dashboard, still on its way" onOpenGoblin={noop}>
        <ShowPicture url={null} alt="The export dashboard" width={640} height={400} />
      </Show>
      <Show line="Look at this, Overlord." persona="general" goblinName="Wren" quest={null} caption="A goblin the crew no longer lists">
        <ShowPicture url={exportDashboard} alt="The export dashboard" width={640} height={400} />
      </Show>
      <FoldLine icon="images" label="6 shows" isOpen={false} onClick={noop} />
    </div>
  );
}

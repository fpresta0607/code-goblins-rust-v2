import checkoutAfter from "../assets/shows/checkout-after.png";
import retryMap from "../assets/shows/checkout-retry-map.png";
import exportDashboard from "../assets/shows/export-dashboard.jpg";
import loginMockup from "../assets/shows/login-mockup.png";
import { Goblin } from "../ui/goblin";
import type { GoblinState } from "../ui/goblin-art";
import { CrewGrid, type CrewGridSquare } from "../ui/crew-grid";
import { Tile } from "../ui/tile";
import { noop } from "./fixtures";

const NAMES = [
  "Pip", "Moss", "Fern", "Iris", "Rollo", "Hazel", "Otis", "Wren", "Fig", "Bramble",
  "Juniper", "Sorrel", "Tansy", "Rook", "Briar", "Clover", "Nettle", "Thistle", "Basil", "Sage",
  "Ash", "Burdock", "Chervil", "Dill", "Elder", "Fennel", "Ginger", "Heather", "Ivy", "Kale",
  "Lovage", "Mallow", "Nutmeg", "Oak", "Parsley", "Quince", "Rue", "Saffron", "Tarragon", "Yarrow",
];
const QUESTS = [
  "Login timeout fix", "Checkout retry", "Export speed", "Dark mode", "Search ranking", "Upload limits", "Billing emails", "Audit log",
  "Onboarding tour", "Rate limiter", "Image resize", "Session cleanup", "Webhook retries", "Profile page", "Cache warmup", "Report export",
  "Invite flow", "Settings polish", "Mobile nav", "Error pages",
];
const ROLES = [
  { persona: "builder", role: "Builder" },
  { persona: "reviewer", role: "Reviewer" },
  { persona: "tester", role: "Tester" },
  { persona: "planner", role: "Planner" },
  { persona: "finisher", role: "Finisher" },
];
const STATES: readonly GoblinState[] = ["working", "working", "waiting", "working", "thinking", "done", "working", "waiting"];
const STEPS = ["Running cargo test login", "Reading src/auth/session.rs", "Comparing the checkout screenshots", "Writing the retry queue", null];
const PICTURES = [loginMockup, checkoutAfter, retryMap, exportDashboard];

function crewSquares(count: number): CrewGridSquare[] {
  return Array.from({ length: count }, (_, index) => {
    const { persona, role } = ROLES[index % ROLES.length];
    const state = STATES[index % STATES.length];
    const title = QUESTS[index % QUESTS.length];
    const picture = index % 3 === 0 ? PICTURES[(index / 3) % PICTURES.length] : null;
    return {
      id: `goblin-${index}`,
      persona,
      state,
      title,
      goblinName: NAMES[index],
      step: state === "working" || state === "thinking" ? STEPS[index % STEPS.length] : null,
      label: `${title}, ${NAMES[index]}, ${role}, atlas`,
      picture: picture && <img src={picture} alt={title} draggable={false} className="size-full object-cover object-top" />,
      onOpen: noop,
    };
  });
}

type CrewTileFixtureProps = { count: number; isPhone?: boolean };

export function CrewTileFixture({ count, isPhone = false }: CrewTileFixtureProps) {
  return (
    <Tile lead={<Goblin persona="general" state="idle" size="sm" />} name="Crew" detail={`${count} goblins`} onNewTile={noop} onClose={noop}>
      <div className="p-4">
        <CrewGrid label={`Crew of ${count}`} squares={crewSquares(count)} isPhone={isPhone} />
      </div>
    </Tile>
  );
}

import { ProjectPicker } from "../ui/project-picker";
import {
  FILE_ADDRESS,
  FILE_REFUSAL,
  IDLE_PIP_OWNER,
  LINES,
  NOBODY,
  OWN_ADDRESS,
  PIP_CLICKING,
  PIP_OWNER,
  SAMPLE_ADDRESS,
  TAB_ROWS,
  UNLISTED_ADDRESS,
  UNLISTED_MARK,
  YOU,
  YOU_REFUSING,
} from "./browser-fixtures";
import { BrowserSitesState } from "./browser-sites-state";
import { BrowserState } from "./browser-state";
import { PROJECT_ROWS, QUEST_ROWS } from "./files-fixtures";
import { noop } from "./fixtures";
import { GallerySection } from "./gallery-section";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

const PIP_WATCHED = { owner: PIP_OWNER, address: SAMPLE_ADDRESS, acting: PIP_CLICKING, control: "watching", canControl: true } as const;
const PIP_DRIVEN = { ...PIP_WATCHED, acting: YOU, control: "driving" } as const;
const MY_TAB = { owner: { kind: "you" }, address: OWN_ADDRESS, acting: null, control: "watching", canControl: true } as const;

export function BrowserSection() {
  return (
    <GallerySection id="browser" title="Browser">
      <StateGrid title="Browser states">
        <StateTile isBare icon="globe" name="Browser" detail="choose a project">
          <ProjectPicker projects={PROJECT_ROWS} quests={QUEST_ROWS} onChoose={noop} />
        </StateTile>
        <BrowserSitesState />
        <BrowserState detail="watching a goblin" tab={PIP_WATCHED} />
        <BrowserState detail="goblin idle" tab={{ ...PIP_WATCHED, owner: IDLE_PIP_OWNER, acting: NOBODY }} />
        <BrowserState detail="taking control" tab={{ ...PIP_WATCHED, control: "asking" }} />
        <BrowserState detail="in control" tab={PIP_DRIVEN} />
        <BrowserState detail="calls refused" tab={{ ...PIP_DRIVEN, acting: YOU_REFUSING }} />
        <BrowserState detail="your tab" tab={MY_TAB} />
        <BrowserState detail="unlisted address" tab={{ ...MY_TAB, address: UNLISTED_ADDRESS, mark: UNLISTED_MARK }} />
        <BrowserState detail="engine refused" tab={{ ...MY_TAB, draft: FILE_ADDRESS, refusal: FILE_REFUSAL }} />
        <BrowserState detail="tab list" tab={{ ...PIP_WATCHED, tabs: TAB_ROWS, isTabListOpen: true }} />
        <BrowserState detail="no tabs" tab={{ owner: null, address: "", acting: null, control: "watching", canControl: true, tabs: [] }} />
        <BrowserState detail="phone width" tab={{ ...PIP_WATCHED, canControl: false }} />
        <BrowserState detail="phone menu" tab={{ ...MY_TAB, canControl: false, isMenuOpen: true }} />
        <BrowserState detail="opening" line={LINES.opening} />
        <BrowserState detail="not served" line={LINES.unserved} />
        <BrowserState detail="no browser" line={LINES.stopped} />
        <BrowserState detail="closed" line={LINES.closed} />
        <BrowserState detail="disconnected" line={LINES.lost} />
        <BrowserState detail="unexpected message" line={LINES.refused} />
      </StateGrid>
    </GallerySection>
  );
}

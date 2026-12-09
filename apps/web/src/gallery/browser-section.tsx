import { ProjectPicker } from "../ui/project-picker";
import { ENGINE_ADDRESS, ENGINE_REFUSAL, FILE_ADDRESS, FILE_REFUSAL, LINES, NOBODY, PIP_CLICKING, YOU, YOU_REFUSING } from "./browser-fixtures";
import { BrowserState } from "./browser-state";
import { PROJECT_ROWS, QUEST_ROWS } from "./files-fixtures";
import { noop } from "./fixtures";
import { GallerySection } from "./gallery-section";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

const WATCHING = { control: "watching", canControl: true, draft: "", refusal: null } as const;
const DRIVING = { ...WATCHING, control: "driving" } as const;

export function BrowserSection() {
  return (
    <GallerySection id="browser" title="Browser">
      <StateGrid title="Browser states">
        <StateTile isBare icon="globe" name="Browser" detail="choose a project">
          <ProjectPicker projects={PROJECT_ROWS} quests={QUEST_ROWS} onChoose={noop} />
        </StateTile>
        <BrowserState detail="watching a goblin" page={{ ...WATCHING, acting: PIP_CLICKING }} />
        <BrowserState detail="nobody acting" page={{ ...WATCHING, acting: NOBODY }} />
        <BrowserState detail="taking control" page={{ ...WATCHING, acting: PIP_CLICKING, control: "asking" }} />
        <BrowserState detail="in control" page={{ ...DRIVING, acting: YOU }} />
        <BrowserState detail="calls refused" page={{ ...DRIVING, acting: YOU_REFUSING, draft: "http://localhost:3000/dashboard" }} />
        <BrowserState detail="file refused" page={{ ...DRIVING, acting: YOU, draft: FILE_ADDRESS, refusal: FILE_REFUSAL }} />
        <BrowserState detail="engine refused" page={{ ...DRIVING, acting: YOU, draft: ENGINE_ADDRESS, refusal: ENGINE_REFUSAL }} />
        <BrowserState detail="phone width" page={{ ...WATCHING, acting: PIP_CLICKING, canControl: false }} />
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

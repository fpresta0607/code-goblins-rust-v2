import { SiteCard } from "../ui/browser/site-card";
import { ListGroup } from "../ui/list-group";
import { PanelBody } from "../ui/panel-body";
import { ProjectPicker } from "../ui/project-picker";
import { SITE_CARDS } from "./browser-fixtures";
import { PROJECT_ROWS, QUEST_ROWS } from "./files-fixtures";
import { noop } from "./fixtures";
import sampleSite from "./sample-site.jpg";
import { StateTile } from "./state-tile";

export function BrowserSitesState() {
  return (
    <StateTile isBare icon="globe" name="Browser" detail="running sites">
      <PanelBody>
        <ListGroup label="Sites">
          <div className="grid grid-site-cards gap-3">
            {SITE_CARDS.map((card) => (
              <SiteCard key={card.id} card={card} pictureUrl={card.pictureDigest ? sampleSite : null} onOpen={noop} />
            ))}
          </div>
        </ListGroup>
      </PanelBody>
      <ProjectPicker projects={PROJECT_ROWS} quests={QUEST_ROWS} onChoose={noop} />
    </StateTile>
  );
}

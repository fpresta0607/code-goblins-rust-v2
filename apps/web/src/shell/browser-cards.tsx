import { useMemo } from "react";
import { createSitesClient, type Site } from "../browser-sites";
import { ListGroup } from "../ui/list-group";
import { StateLine } from "../ui/state-line";
import { goblinLookup, siteCards } from "./browser-model";
import { FetchedSiteCard } from "./fetched-site-card";
import { useServedPoll } from "./use-served-poll";
import { useShell } from "./shell-context";

const SITES_POLL_MS = 5_000;

export function BrowserCards({ onOpen }: { onOpen: (site: Site) => void }) {
  const { token, projects, crewSources } = useShell();
  const client = useMemo(() => createSitesClient(token), [token]);
  const { state } = useServedPoll(client.sites, SITES_POLL_MS);
  if (state.status === "loading" || state.status === "unavailable") return null;
  if (state.status === "error") {
    return (
      <div className="px-4 pt-2">
        <StateLine kind="error" text={state.message} />
      </div>
    );
  }
  const projectName = (projectId: string) => projects.find((project) => project.id === projectId)?.name ?? projectId;
  const cards = siteCards(state.data, projectName, goblinLookup(crewSources));
  if (cards.length === 0) return null;
  return (
    <div className="px-4 pt-2">
      <ListGroup label="Sites" data-feature="browser-sites">
        <div className="grid grid-site-cards gap-3">
          {cards.map((card, index) => (
            <FetchedSiteCard key={card.id} card={card} client={client} onOpen={() => onOpen(state.data.sites[index])} />
          ))}
        </div>
      </ListGroup>
    </div>
  );
}

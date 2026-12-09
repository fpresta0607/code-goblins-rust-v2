import { useRef } from "react";
import type { SitesClient } from "../browser-sites";
import type { SiteCardView } from "../ui/browser/browser-types";
import { SiteCard } from "../ui/browser/site-card";
import { usePicture } from "./use-picture";
import { useSeen } from "./use-seen";

type FetchedSiteCardProps = {
  card: SiteCardView;
  client: SitesClient;
  onOpen: () => void;
};

export function FetchedSiteCard({ card, client, onOpen }: FetchedSiteCardProps) {
  const cardRef = useRef<HTMLButtonElement>(null);
  const isSeen = useSeen(cardRef);
  const digest = card.pictureDigest;
  const picture = usePicture(isSeen && digest !== null ? (signal) => client.picture(digest, signal) : null, digest ?? card.id);
  return <SiteCard ref={cardRef} card={card} pictureUrl={picture.status === "ready" ? picture.data.url : null} onOpen={onOpen} />;
}

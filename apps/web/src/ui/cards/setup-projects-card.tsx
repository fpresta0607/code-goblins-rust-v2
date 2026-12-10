import type { HTMLAttributes } from "react";
import { DialogueFrame } from "../dialogue-frame";
import { CardHeader } from "./card-header";
import { FolderBrowser, type FolderBrowserProps } from "./folder-browser";
import { ProjectChoice, type ProjectChoiceProps } from "./project-choice";
import { ProjectsOffer, type ProjectsOfferProps } from "./projects-offer";
import { RepositoryPicker, type RepositoryPickerProps } from "./repository-picker";

export type SetupProject = { id: string; name: string };

/** Where the card is: offering a folder, browsing to one, listing what is in it, or choosing the CEO's project. */
export type ProjectsView =
  | ({ kind: "offer" } & ProjectsOfferProps)
  | ({ kind: "browse" } & FolderBrowserProps)
  | ({ kind: "repositories" } & RepositoryPickerProps)
  | ({ kind: "choice" } & ProjectChoiceProps);

type SetupProjectsCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & { view: ProjectsView };

export function SetupProjectsCard({ view, "data-feature": feature }: SetupProjectsCardProps) {
  return (
    <DialogueFrame data-feature={feature} className="setup-card flex w-setup max-w-full flex-col" bodyClassName="flex min-h-0 flex-col gap-3 p-4">
      <CardHeader persona="ceo" title="Next, your projects" meta="2 of 3" />
      {view.kind === "offer" && <ProjectsOffer {...view} />}
      {view.kind === "browse" && <FolderBrowser {...view} />}
      {view.kind === "repositories" && <RepositoryPicker {...view} />}
      {view.kind === "choice" && <ProjectChoice {...view} />}
    </DialogueFrame>
  );
}

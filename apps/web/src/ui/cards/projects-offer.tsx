import { Icon } from "../../Icon";
import type { Places } from "../../folders-api";
import { Keycap } from "../keycap";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";

export type ProjectsOfferProps = {
  places: Loadable<Places>;
  isBusy: boolean;
  failure?: string;
  onYes: () => void;
  onChoose: () => void;
  onCreate: () => void;
  onRetry?: () => void;
  onBack: () => void;
};

/** The folder the engine found, or the one it offers to make where there is none. */
export function ProjectsOffer({ places, isBusy, failure, onYes, onChoose, onCreate, onRetry, onBack }: ProjectsOfferProps) {
  const suggested = places.status === "ready" ? places.data.suggested : null;
  return (
    <>
      <div data-feature="first-run-folder" className="grid min-h-0 content-start gap-2">
        <Loaded state={places} unavailable="Folders are not reported yet" onRetry={onRetry}>
          {(found) => (
            <>
              <p className="text-lg">{found.suggested ? "Is this your projects folder?" : "No projects folder yet"}</p>
              <p className="flex items-center gap-3">
                <Icon name="folder" className="flex-none text-muted" />
                <span className="min-w-0 font-semibold wrap-anywhere">{(found.suggested ?? found.new_folder).shown}</span>
              </p>
            </>
          )}
        </Loaded>
      </div>
      {failure && <StateLine kind="error" text={failure} />}
      <CardFoot>
        <TextButton onClick={onBack}>Back</TextButton>
        <span className="flex-1" />
        {places.status === "ready" && (
          <>
            <TextButton disabled={isBusy} onClick={onChoose}>
              Choose another
            </TextButton>
            {suggested ? (
              <Keycap autoFocus onClick={onYes}>
                Yes
              </Keycap>
            ) : (
              <Keycap autoFocus disabled={isBusy} onClick={onCreate}>
                Create Projects
              </Keycap>
            )}
          </>
        )}
      </CardFoot>
    </>
  );
}

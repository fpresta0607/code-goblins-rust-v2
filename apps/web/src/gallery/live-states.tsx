import { useState } from "react";
import { CardFoot } from "../ui/cards/card-foot";
import { PanelBody } from "../ui/panel-body";
import { SettingsLive } from "../ui/settings/settings-live";
import { TextButton } from "../ui/text-button";
import { UsageLive } from "../ui/usage/usage-live";
import { noop } from "./fixtures";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

/** Sent with each request. The gallery has no controller token of its own. */
const GALLERY_TOKEN = "gallery";

/** The live tiles, asking whatever serves this page. Nothing is asked until the button is pressed. */
export function LiveStates() {
  const [isLive, setIsLive] = useState(false);
  return (
    <StateGrid title="Live: what the engine answers">
      <StateTile isBare icon="settings" name="Settings" detail="live">
        {isLive ? (
          <SettingsLive token={GALLERY_TOKEN} onOpenTerminal={noop} />
        ) : (
          <PanelBody>
            <CardFoot>
              <TextButton onClick={() => setIsLive(true)}>Ask the engine</TextButton>
            </CardFoot>
          </PanelBody>
        )}
      </StateTile>
      {isLive && (
        <StateTile isBare icon="gauge" name="Usage" detail="live">
          <UsageLive token={GALLERY_TOKEN} />
        </StateTile>
      )}
    </StateGrid>
  );
}

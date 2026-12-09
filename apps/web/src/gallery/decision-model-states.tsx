import { briefsSent, grantedProjects, providerName } from "../ui/decision-model-rules";
import { DecisionModelSection } from "../ui/settings/decision-model-section";
import { SendConfirm } from "../ui/settings/send-confirm";
import { DECISION_MODEL, DECISIONS, GALLERY_TIME_ZONE, IDLE_ACTIONS, NEEDS_KEY_MODEL, UNPRICED_MODEL } from "./decision-model-fixtures";
import { noop } from "./fixtures";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

const ready = <Data,>(data: Data) => ({ status: "ready", data }) as const;

export function DecisionModelStates() {
  return (
    <StateGrid title="Decision model">
      <StateTile icon="settings" name="Settings" detail="decision model on">
        <DecisionModelSection model={ready(DECISION_MODEL)} decisions={ready(DECISIONS)} isBusy={false} failure={null} staleError="" timeZone={GALLERY_TIME_ZONE} actions={IDLE_ACTIONS} />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="unpriced model, off">
        <DecisionModelSection model={ready(UNPRICED_MODEL)} decisions={ready([])} isBusy={false} failure={null} staleError="" timeZone={GALLERY_TIME_ZONE} actions={IDLE_ACTIONS} />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="needs a key, press refused">
        <DecisionModelSection
          model={ready(NEEDS_KEY_MODEL)}
          decisions={{ status: "loading" }}
          isBusy={false}
          failure="the decision model settings changed since revision 6; read them again"
          staleError=""
          timeZone={GALLERY_TIME_ZONE}
          actions={IDLE_ACTIONS}
        />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="route gone after a read">
        <DecisionModelSection model={ready(DECISION_MODEL)} decisions={ready(DECISIONS)} isBusy={false} failure={null} staleError="Request failed (404)." timeZone={GALLERY_TIME_ZONE} actions={IDLE_ACTIONS} />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="decision model unreadable">
        <DecisionModelSection
          model={{ status: "error", message: "The controller returned a decision model this screen does not understand." }}
          decisions={{ status: "loading" }}
          isBusy={false}
          failure={null}
          staleError=""
          actions={IDLE_ACTIONS}
        />
      </StateTile>
      <StateTile icon="settings" name="Settings" detail="briefs about to be sent">
        <SendConfirm line={briefsSent(grantedProjects({ ...DECISION_MODEL, projects: DECISION_MODEL.projects.map((project) => ({ ...project, may_send: true })) }), providerName(DECISION_MODEL))} confirmLabel="Turn on" isBusy={false} onConfirm={noop} onCancel={noop} />
      </StateTile>
    </StateGrid>
  );
}

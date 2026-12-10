import { Icon, type IconName } from "../../Icon";
import { AccountLine } from "../cards/account-line";

type AboutLinksProps = {
  /** The release the app has a note for, when it has one. */
  releaseVersion: string | null;
  onWhatsNew: () => void;
  onHelp: () => void;
  onClassicWorkspace: () => void;
};

/** What About leads to, under the version and its updates. */
export function AboutLinks({ releaseVersion, onWhatsNew, onHelp, onClassicWorkspace }: AboutLinksProps) {
  const link = (target: string, icon: IconName, name: string, detail: string, onSelect: () => void) => (
    <div data-setting={target} className="grid">
      <AccountLine lead={<Icon name={icon} className="mx-1 size-icon-lg text-muted" />} name={name} detail={detail} onSelect={onSelect} />
    </div>
  );
  return (
    <div className="grid gap-1 pt-2">
      {releaseVersion !== null && link("whats-new", "sparkle", "What's new", `Goblins ${releaseVersion}`, onWhatsNew)}
      {link("help", "spark", "Help", "ways to start, keys", onHelp)}
      {link("classic-workspace", "external", "Classic workspace", "terminal, files, Git, connections, quests", onClassicWorkspace)}
    </div>
  );
}

import { GIT_SECTION_VIEWS, GIT_SECTIONS, type GitSection } from "../ui/git/git-sections";
import { MenuButton } from "../ui/menu-button";
import { useShell } from "./shell-context";

export function GitSectionMenu({ tileId, section }: { tileId: string; section: GitSection }) {
  const { tiles } = useShell();
  return (
    <MenuButton
      isTitle
      label="Section"
      choices={GIT_SECTIONS.map((id) => ({ id, ...GIT_SECTION_VIEWS[id] }))}
      value={section}
      onChoose={(next) => tiles.open({ kind: "git", section: next, projectId: null, selection: null }, tileId)}
    >
      {GIT_SECTION_VIEWS[section].label}
    </MenuButton>
  );
}

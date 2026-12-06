import { Icon, type IconName } from "./Icon";
import { PanelMore } from "./panel-more";
import type { PanelControl } from "./panel-row";

export type HomeTile = "Resources" | "Queue" | "Workflows" | `session:${string}`;
export const MAX_HOME_VIEWS = 12;
export interface AddableTile { tile: HomeTile; name: string }

// Adapted from Code Goblins' HomePanelRow: the same + menu and view chips,
// scoped here to implemented Rust session and resource views.
export function HomePanelRow({ open, addable, onToggle }: {
  open: AddableTile[]; addable: AddableTile[]; onToggle: (tile: HomeTile) => void;
}) {
  const icon = (tile: HomeTile): IconName => tile === "Resources" ? "drive" : tile === "Queue" || tile === "Workflows" ? "kanban" : "terminal";
  const controls: PanelControl[] = addable.filter(({ tile }) => !open.some((p) => p.tile === tile)).map(({ tile, name }) => ({
    id: tile, name, label: name, icon: icon(tile), importance: 0, onPress: () => onToggle(tile),
  }));
  return <div className="home-panel-row" role="group" aria-label="Home views">
    {open.map(({ tile, name }) => <button key={tile} aria-pressed="true" onClick={() => onToggle(tile)}><Icon name={icon(tile)} /><span>{name}</span><Icon name="close" /></button>)}
    {controls.length > 0 && <PanelMore name={open.length >= MAX_HOME_VIEWS ? "Close a view before adding another" : "Add a view"} icon="plus" controls={controls} disabled={open.length >= MAX_HOME_VIEWS} />}
    {open.length >= MAX_HOME_VIEWS && <span className="view-limit">{MAX_HOME_VIEWS} views open</span>}
  </div>;
}

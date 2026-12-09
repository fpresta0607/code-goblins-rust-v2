import { Icon } from "../Icon";
import { A2uiSurfaces, useA2uiSurfaces } from "../a2ui-surfaces";

export default function AgentSurface({ raw, readOnly }: { raw: string; readOnly: boolean }) {
  const loaded = useA2uiSurfaces(raw, readOnly);
  if (loaded.status === "invalid") return <p className="muted">Unsupported or invalid A2UI surface.</p>;
  if (loaded.status === "loading") return null;
  return <div className="goblin-a2ui" data-read-only={readOnly}>
    <div className="arcade-artifact-heading"><Icon name="arrange" /><span>{readOnly ? "Quest evidence" : "Agent artifact"}</span></div>
    <A2uiSurfaces surfaces={loaded.surfaces} />
  </div>;
}

import { useEffect, useState } from "react";
import { A2uiSurface, MarkdownComponentContext } from "@a2ui/react";
import { injectStyles } from "@a2ui/react/styles";
import Markdown from "react-markdown";
import { Icon } from "../Icon";
import { loadA2ui } from "../a2ui-message";
import { basicCatalog } from "@a2ui/web_core/v0_9/basic_catalog";
import { goblinsQuestCatalog } from "../goblins-a2ui-catalog";

function SurfaceText({ markdown }: { markdown: string }) {
  return <Markdown skipHtml disallowedElements={["a", "img"]} unwrapDisallowed>{markdown}</Markdown>;
}

export default function AgentSurface({ raw, readOnly }: { raw: string; readOnly: boolean }) {
  const [loaded, setLoaded] = useState<{raw: string; readOnly: boolean; result: ReturnType<typeof loadA2ui> | "invalid"} | null>(null);
  useEffect(() => {
    let processor: ReturnType<typeof loadA2ui>;
    try {
      processor = loadA2ui(raw, readOnly, [basicCatalog, goblinsQuestCatalog]);
    } catch {
      setLoaded({raw, readOnly, result: "invalid"});
      return;
    }
    injectStyles();
    setLoaded({raw, readOnly, result: processor});
    return () => processor.dispose();
  }, [raw, readOnly]);
  // Do not retain an interactive surface across payload or permission changes.
  const result = loaded?.raw === raw && loaded.readOnly === readOnly ? loaded.result : null;
  if (result === "invalid") return <p className="muted">Unsupported or invalid A2UI surface.</p>;
  if (!result || !result.model.surfacesMap.size) return null;
  return <div className="goblin-a2ui" data-read-only={readOnly}>
    <div className="arcade-artifact-heading"><Icon name="arrange" /><span>{readOnly ? "Quest evidence" : "Agent artifact"}</span></div>
    <MarkdownComponentContext.Provider value={SurfaceText}>
      {Array.from(result.model.surfacesMap.values()).map(surface => (
        <A2uiSurface key={surface.id} surface={surface} />
      ))}
    </MarkdownComponentContext.Provider>
  </div>;
}

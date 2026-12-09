import { useEffect, useState } from "react";
import { A2uiSurface, MarkdownComponentContext } from "@a2ui/react";
import { basicCatalog } from "@a2ui/web_core/v0_9/basic_catalog";
import Markdown from "react-markdown";
import { drawnSurfaces, loadA2ui } from "./a2ui-message";
import { goblinsQuestCatalog } from "./goblins-a2ui-catalog";

type Surfaces = ReturnType<typeof drawnSurfaces>;
export type LoadedSurfaces = { status: "loading" } | { status: "invalid" } | { status: "ready"; surfaces: Surfaces };

function SurfaceText({ markdown }: { markdown: string }) {
  return (
    <Markdown skipHtml disallowedElements={["a", "img"]} unwrapDisallowed>
      {markdown}
    </Markdown>
  );
}

export function useA2uiSurfaces(raw: string, readOnly: boolean): LoadedSurfaces {
  const [loaded, setLoaded] = useState<{ raw: string; readOnly: boolean; surfaces: LoadedSurfaces } | null>(null);
  useEffect(() => {
    let processor: ReturnType<typeof loadA2ui>;
    try {
      processor = loadA2ui(raw, readOnly, [basicCatalog, goblinsQuestCatalog]);
    } catch {
      setLoaded({ raw, readOnly, surfaces: { status: "invalid" } });
      return;
    }
    const surfaces = drawnSurfaces(processor);
    setLoaded({ raw, readOnly, surfaces: surfaces.length > 0 ? { status: "ready", surfaces } : { status: "invalid" } });
    return () => processor.dispose();
  }, [raw, readOnly]);
  return loaded?.raw === raw && loaded.readOnly === readOnly ? loaded.surfaces : { status: "loading" };
}

export function A2uiSurfaces({ surfaces }: { surfaces: Surfaces }) {
  return (
    <MarkdownComponentContext.Provider value={SurfaceText}>
      {surfaces.map((surface) => (
        <A2uiSurface key={surface.id} surface={surface} />
      ))}
    </MarkdownComponentContext.Provider>
  );
}

import { createComponentImplementation, type ReactCatalogComponent } from "@a2ui/react";
import { Catalog } from "@a2ui/web_core";
import { CommonSchemas } from "@a2ui/web_core/v0_9";
import { basicCatalog } from "@a2ui/web_core/v0_9/basic_catalog";
import { z } from "zod";
import { Icon } from "./Icon";
import { QUEST_CATALOG } from "./a2ui-message";

/** A Goblins-owned, passive presentation component. No status, verification,
 * role, or authority can be inferred from this agent-authored title. */
const QuestPanel = createComponentImplementation(
  {
    name: "QuestPanel",
    schema: z.object({
      title: z.string().min(1).max(120),
      child: CommonSchemas.ComponentId,
    }),
  },
  ({props, buildChild}) => (
    <section className="goblin-quest-surface" aria-label={props.title}>
      <header className="goblin-quest-plaque"><Icon name="task" /><h3>{props.title}</h3></header>
      <div className="goblin-quest-content">{buildChild(props.child)}</div>
    </section>
  ),
);

const components: ReactCatalogComponent[] = [
  ...Array.from(basicCatalog.components.values()),
  QuestPanel,
];

export const goblinsQuestCatalog = new Catalog<ReactCatalogComponent>(
  QUEST_CATALOG,
  "0.9",
  components,
  Array.from(basicCatalog.functions.values()),
);

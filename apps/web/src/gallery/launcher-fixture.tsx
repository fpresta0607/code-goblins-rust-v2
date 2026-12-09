import { useState } from "react";
import { Icon } from "../Icon";
import { Launcher } from "../ui/launcher";
import { CrewRow } from "../ui/crew-row";
import { GoblinMeta } from "../ui/goblin-meta";
import { ResultRow } from "../ui/result-row";
import { noop } from "./fixtures";

export function LauncherFixture() {
  const [query, setQuery] = useState("");
  return (
    <Launcher
      query={query}
      onQueryChange={setQuery}
      onOpenTool={noop}
      recents={
        <>
          <CrewRow
            persona="builder"
            state="working"
            title="Login tests"
            detail={<GoblinMeta goblinName="Pip" repository="atlas" harness="codex" />}
            onSelect={noop}
          />
          <ResultRow
            icon="diff"
            title="session.rs"
            detail={
              <>
                <Icon name="repo" className="size-3" />
                fix/login-refresh
              </>
            }
            onClick={noop}
          />
          <ResultRow
            icon="globe"
            title="localhost:5173"
            detail={
              <>
                <Icon name="repo" className="size-3" />
                atlas
              </>
            }
            onClick={noop}
          />
        </>
      }
    />
  );
}

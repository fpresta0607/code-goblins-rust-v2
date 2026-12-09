import { projectOfChat } from "../chat-session";
import type { Show as ShowRecord, ShowFigure } from "../shows-api";
import { Show } from "../ui/stream/show";
import { ShowChange } from "../ui/stream/show-change";
import { ShowExplain } from "../ui/stream/show-explain";
import { ShowPair } from "../ui/stream/show-pair";
import { ShowProgress } from "../ui/stream/show-progress";
import { Artifact } from "./artifact";
import { memberForChat } from "./crew-model";
import { FetchedShowPicture } from "./fetched-show-picture";
import { useShell } from "./shell-context";
import { explainRequest, showSubject } from "./shows-model";

type ShowViewProps = { show: ShowRecord; onAsk?: (text: string) => void };

export function ShowView({ show, onAsk }: ShowViewProps) {
  const { crewSources, chats, projects, tiles, openGoblin } = useShell();
  const member = memberForChat(show.chat_id, crewSources);
  const quest = member?.title ?? null;
  const open = member ? () => openGoblin(show.chat_id) : undefined;
  const projectId = projectOfChat(chats.find((chat) => chat.id === show.chat_id), projects);
  const subject = showSubject(show);
  const { piece } = show;
  const figure = (shown: ShowFigure) =>
    shown.kind === "picture" ? <FetchedShowPicture picture={shown.picture} alt={subject} onOpen={open} /> : <Artifact part={{ kind: "widget", widget: shown.widget }} projectId={null} />;
  return (
    <Show
      label={`${show.goblin}: ${show.caption ?? subject}`}
      line={show.in_chat ? show.line : null}
      persona={member?.persona ?? "general"}
      goblinName={show.goblin}
      quest={quest}
      caption={show.caption}
      onOpenGoblin={open}
      onExplain={onAsk && (() => onAsk(explainRequest(show, quest)))}
    >
      {piece.kind === "picture" && <FetchedShowPicture picture={piece.picture} alt={subject} onOpen={open} />}
      {piece.kind === "pair" && (
        <ShowPair
          before={<FetchedShowPicture picture={piece.before} alt={subject} label="Before" onOpen={open} />}
          after={<FetchedShowPicture picture={piece.after} alt={subject} label="After" onOpen={open} />}
        />
      )}
      {piece.kind === "widget" && <Artifact part={{ kind: "widget", widget: piece.widget }} projectId={null} />}
      {piece.kind === "change" && (
        <ShowChange
          path={piece.change.path}
          added={piece.change.added}
          removed={piece.change.removed}
          rows={piece.change.lines}
          onOpen={projectId === null ? undefined : () => tiles.open({ kind: "files", projectId, path: piece.change.path })}
        />
      )}
      {piece.kind === "explain" && (
        <ShowExplain title={piece.title} body={piece.body}>
          {piece.figure && figure(piece.figure)}
        </ShowExplain>
      )}
      {piece.kind === "progress" && <ShowProgress stepsDone={piece.stepsDone} stepsTotal={piece.stepsTotal} stage={show.stage} happened={piece.happened} next={piece.next} />}
    </Show>
  );
}

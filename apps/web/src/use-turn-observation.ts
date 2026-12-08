import { useEffect, useRef, useState } from "react";
import { TurnObservationPool, type TurnSnapshot } from "./shared-turn-observation";
import type { ChatEvent, ChatTurn, WorkspaceClient } from "./workspace-api";

const pools = new WeakMap<WorkspaceClient,TurnObservationPool<ChatEvent>>();
const empty: TurnSnapshot<ChatEvent> = {events:[],error:""};
function pool(api: WorkspaceClient) {
  let value = pools.get(api);
  if (!value) { value = new TurnObservationPool(); pools.set(api,value); }
  return value;
}

export function useTurnObservation(api: WorkspaceClient, chatId: string, turn: ChatTurn) {
  const key = JSON.stringify([chatId,turn.id]);
  const stage = useRef({state:turn.state,updated_at_ms:turn.updated_at_ms});
  stage.current = {state:turn.state,updated_at_ms:turn.updated_at_ms};
  const [observed,setObserved] = useState<{api:WorkspaceClient; key:string; snapshot:TurnSnapshot<ChatEvent>}>();
  useEffect(() => pool(api).subscribe(key,turn.id,stage.current,
    (after,signal) => api.turnEvents(chatId,turn.id,after,signal),
    snapshot => setObserved({api,key,snapshot}),
    (after,signal,publish) => api.observeTurn(chatId,turn.id,after,signal,publish)),[api,chatId,key,turn.id]);
  useEffect(() => { pool(api).update(key,stage.current); },[api,key,turn.state,turn.updated_at_ms]);
  return observed?.api === api && observed.key === key ? observed.snapshot : empty;
}

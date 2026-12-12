import { useEffect, useRef, useState } from "react";
import { TurnObservationPool, type TurnSnapshot } from "./shared-turn-observation";
import type { ChatEvent, ChatTurn, WorkspaceClient } from "./workspace-api";

const pools = new WeakMap<WorkspaceClient,TurnObservationPool<ChatEvent>>();
const empty: TurnSnapshot<ChatEvent> = {events:[],error:"",isComplete:false};
function pool(api: WorkspaceClient) {
  let value = pools.get(api);
  if (!value) { value = new TurnObservationPool(); pools.set(api,value); }
  return value;
}

export function useTurnObservation(api: WorkspaceClient, chatId: string, turn: ChatTurn | null) {
  const turnId = turn?.id ?? null;
  const key = turnId === null ? "" : JSON.stringify([chatId,turnId]);
  const current = {state:turn?.state ?? "",updated_at_ms:turn?.updated_at_ms ?? 0};
  const stage = useRef(current);
  stage.current = current;
  const [observed,setObserved] = useState<{api:WorkspaceClient; key:string; snapshot:TurnSnapshot<ChatEvent>}>();
  useEffect(() => {
    if (turnId === null) return;
    return pool(api).subscribe(key,turnId,stage.current,
      (after,signal) => api.turnEvents(chatId,turnId,after,signal),
      snapshot => setObserved({api,key,snapshot}),
      (after,signal,publish) => api.observeTurn(chatId,turnId,after,signal,publish));
  },[api,chatId,key,turnId]);
  useEffect(() => { if (turnId !== null) pool(api).update(key,stage.current); },[api,key,turnId,current.state,current.updated_at_ms]);
  return turnId !== null && observed?.api === api && observed.key === key ? observed.snapshot : empty;
}

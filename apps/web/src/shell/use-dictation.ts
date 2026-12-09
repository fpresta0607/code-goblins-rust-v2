import { useCallback, useEffect, useRef, useState } from "react";
import { dictationKey, dictationTarget, type DictationPhase, type DictationTarget } from "../dictation";
import { recordingWav } from "../speech-audio";
import { errorMessage } from "../use-polled";
import type { WorkspaceClient } from "../workspace-api";

export type DictationComposer = DictationTarget & { projectId: string; insert: (text: string) => void };
export type DictationState = { chatId: string | null; phase: DictationPhase; note: string };

type Recording = { chatId: string; projectId: string; stream?: MediaStream; recorder?: MediaRecorder; chunks: Blob[]; bytes: number; controller: AbortController; isFinishing: boolean };

const MAX_RECORDING_BYTES = 8 * 1024 * 1024;
const IDLE: DictationState = { chatId: null, phase: "idle", note: "" };

const releaseMicrophone = (recording: Recording) => recording.stream?.getTracks().forEach((track) => track.stop());

function focusedTileId(): string | null {
  return document.activeElement?.closest<HTMLElement>("[data-tile-id]")?.dataset.tileId ?? null;
}

const isInTerminal = () => document.activeElement?.closest(".xterm") != null;

export function useDictation(api: WorkspaceClient) {
  const composers = useRef(new Map<string, DictationComposer>());
  const active = useRef<Recording | null>(null);
  const [state, setState] = useState<DictationState>(IDLE);

  const abandon = useCallback((note: string) => {
    const recording = active.current;
    if (!recording) return;
    active.current = null;
    recording.controller.abort();
    if (recording.recorder && recording.recorder.state !== "inactive") {
      recording.recorder.onstop = null;
      recording.recorder.stop();
    }
    releaseMicrophone(recording);
    setState({ chatId: recording.chatId, phase: "idle", note });
  }, []);

  const transcribe = useCallback(
    async (recording: Recording) => {
      releaseMicrophone(recording);
      if (active.current !== recording) return;
      setState({ chatId: recording.chatId, phase: "transcribing", note: "" });
      try {
        const wav = await recordingWav(recording.chunks);
        const entry = await api.recognizeSpeech(recording.projectId, wav, recording.controller.signal);
        if (active.current !== recording) return;
        active.current = null;
        composers.current.get(recording.chatId)?.insert(entry.text);
        setState({ chatId: recording.chatId, phase: "idle", note: "" });
      } catch (error) {
        if (active.current === recording) abandon(errorMessage(error));
      }
    },
    [api, abandon],
  );

  const start = useCallback(
    async (chatId: string) => {
      const composer = composers.current.get(chatId);
      if (active.current || !composer) return;
      const recording: Recording = { chatId, projectId: composer.projectId, chunks: [], bytes: 0, controller: new AbortController(), isFinishing: false };
      active.current = recording;
      setState({ chatId, phase: "starting", note: "" });
      const isCurrent = () => active.current === recording;
      try {
        const history = await api.speechHistory(recording.projectId, recording.controller.signal);
        if (!isCurrent()) return;
        if (!history.status.configuration_ready) throw new Error(history.status.message);
        if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === "undefined") throw new Error("This window has no microphone");
        const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1 }, video: false });
        recording.stream = stream;
        if (!isCurrent()) {
          releaseMicrophone(recording);
          return;
        }
        if (recording.isFinishing) {
          abandon("");
          return;
        }
        const recorder = new MediaRecorder(stream);
        recording.recorder = recorder;
        recorder.ondataavailable = (event) => {
          if (!isCurrent()) return;
          recording.bytes += event.data.size;
          if (recording.bytes > MAX_RECORDING_BYTES) abandon("The recording grew past its limit");
          else if (event.data.size > 0) recording.chunks.push(event.data);
        };
        recorder.onerror = () => abandon("The microphone stopped");
        recorder.onstop = () => void transcribe(recording);
        recorder.start(250);
        setState({ chatId, phase: "listening", note: "" });
      } catch (error) {
        if (isCurrent()) abandon(errorMessage(error));
      }
    },
    [api, abandon, transcribe],
  );

  const stop = useCallback(() => {
    const recording = active.current;
    if (!recording || recording.isFinishing) return;
    recording.isFinishing = true;
    if (recording.recorder && recording.recorder.state !== "inactive") recording.recorder.stop();
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const meaning = dictationKey(event);
      if (!meaning) return;
      if (meaning.action === "stop") {
        if (meaning.swallow && active.current) event.preventDefault();
        stop();
        return;
      }
      if (isInTerminal()) return;
      event.preventDefault();
      event.stopPropagation();
      if (meaning.action !== "start") return;
      const target = dictationTarget([...composers.current.values()], focusedTileId());
      if (target) void start(target.chatId);
    };
    const hide = () => {
      if (document.hidden) stop();
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("keyup", onKey, true);
    window.addEventListener("blur", stop);
    document.addEventListener("visibilitychange", hide);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("keyup", onKey, true);
      window.removeEventListener("blur", stop);
      document.removeEventListener("visibilitychange", hide);
    };
  }, [start, stop]);

  useEffect(() => () => abandon(""), [abandon]);

  const register = useCallback((composer: DictationComposer) => {
    composers.current.set(composer.chatId, composer);
    return () => {
      if (composers.current.get(composer.chatId) === composer) composers.current.delete(composer.chatId);
    };
  }, []);

  const toggle = useCallback(
    (chatId: string) => {
      if (active.current?.chatId === chatId) stop();
      else void start(chatId);
    },
    [start, stop],
  );

  return { state, register, toggle };
}

export type Dictation = ReturnType<typeof useDictation>;

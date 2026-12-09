import { useEffect, useLayoutEffect, useRef } from "react";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { socketUrl } from "../client";
import { inputFrame, readNotice, TERMINAL_PROTOCOL, type TerminalClient, type TerminalFrame } from "../terminal-api";
import { errorMessage } from "../use-polled";
import { useShell } from "./shell-context";
import { terminalSize, terminalTheme, type Attachment } from "./terminal-model";

type TerminalScreenProps = {
  client: TerminalClient;
  sessionId: string;
  attempt: number;
  isObserving: boolean;
  onAttachment: (attachment: Attachment) => void;
  onInputRefused: (isRefused: boolean) => void;
};

function readToken(element: Element): (name: string) => string {
  const styles = getComputedStyle(element);
  return (name) => styles.getPropertyValue(name).trim();
}

export function TerminalScreen({ client, sessionId, attempt, isObserving, onAttachment, onInputRefused }: TerminalScreenProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const screenRef = useRef<{ terminal: Terminal; fit: FitAddon } | null>(null);
  const { copyText } = useShell();
  const copyRef = useRef(copyText);
  useLayoutEffect(() => {
    copyRef.current = copyText;
  });

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const token = readToken(host);
    const terminal = new Terminal({
      scrollback: 5000,
      cursorBlink: false,
      disableStdin: true,
      allowProposedApi: false,
      minimumContrastRatio: 4.5,
      fontFamily: token("--font-mono"),
      fontSize: parseFloat(token("--text-sm")),
      theme: terminalTheme(token),
    });
    const fit = new FitAddon();
    terminal.loadAddon(fit);
    terminal.open(host);
    fit.fit();
    screenRef.current = { terminal, fit };
    const themeWatch = new MutationObserver(() => {
      terminal.options.theme = terminalTheme(readToken(host));
    });
    themeWatch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    let hasSelectedDuringPress = false;
    const selectionWatch = terminal.onSelectionChange(() => {
      hasSelectedDuringPress = true;
    });
    const release = (event: MouseEvent) => {
      if (hasSelectedDuringPress && terminal.hasSelection()) void copyRef.current(terminal.getSelection(), { x: event.clientX, y: event.clientY });
    };
    const press = (event: PointerEvent) => {
      if (event.button !== 0) return;
      hasSelectedDuringPress = false;
      window.addEventListener("mouseup", release, { once: true });
    };
    host.addEventListener("pointerdown", press);
    return () => {
      themeWatch.disconnect();
      selectionWatch.dispose();
      host.removeEventListener("pointerdown", press);
      window.removeEventListener("mouseup", release);
      screenRef.current = null;
      terminal.dispose();
    };
  }, []);

  useEffect(() => {
    const host = hostRef.current;
    const screen = screenRef.current;
    if (!host || !screen) return;
    const { terminal, fit } = screen;
    let isDisposed = false;
    let isWritable = false;
    let socket: WebSocket | null = null;
    const send = (frame: TerminalFrame) => {
      if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify(frame));
    };
    const stopInput = () => {
      isWritable = false;
      if (screenRef.current === screen) terminal.options.disableStdin = true;
    };
    const input = terminal.onData((data) => {
      if (!isWritable) return;
      const frame = inputFrame(data);
      onInputRefused(frame === null);
      if (frame) send(frame);
    });
    const resize = new ResizeObserver(() => {
      if (!isWritable) return;
      const size = terminalSize(fit.proposeDimensions());
      if (!size || (size.cols === terminal.cols && size.rows === terminal.rows)) return;
      terminal.resize(size.cols, size.rows);
      send({ type: "resize", ...size });
    });
    resize.observe(host);
    const focus = () => {
      if (isWritable) send({ type: "focus", focused: true });
    };
    const blur = () => {
      if (isWritable) send({ type: "focus", focused: false });
    };
    host.addEventListener("focusin", focus);
    host.addEventListener("focusout", blur);

    const attach = async () => {
      const size = terminalSize(fit.proposeDimensions()) ?? { cols: terminal.cols, rows: terminal.rows };
      try {
        const ticket = await client.ticket(sessionId, size.cols, size.rows, isObserving);
        if (isDisposed) return;
        const opened = new WebSocket(socketUrl(ticket.path, window.location.href), [TERMINAL_PROTOCOL, `ticket.${ticket.ticket}`]);
        socket = opened;
        opened.binaryType = "arraybuffer";
        opened.onmessage = (event: MessageEvent<unknown>) => {
          if (isDisposed) return;
          if (event.data instanceof ArrayBuffer) {
            const bytes = new Uint8Array(event.data);
            terminal.write(bytes, () => {
              if (!isDisposed && bytes.byteLength > 0) send({ type: "credit", bytes: bytes.byteLength });
            });
            return;
          }
          const notice = typeof event.data === "string" ? readNotice(event.data) : null;
          if (!notice) {
            stopInput();
            onAttachment({ status: "refused", message: "Unexpected terminal notice" });
            opened.onclose = null;
            opened.close();
            return;
          }
          if (notice.type === "closed") {
            stopInput();
            onAttachment({ status: "detached" });
            return;
          }
          terminal.resize(notice.cols, notice.rows);
          if (notice.type === "ready") {
            isWritable = !ticket.observe && !notice.observe;
            terminal.options.disableStdin = !isWritable;
            onAttachment({ status: isWritable ? "live" : "watching" });
            if (isWritable) terminal.focus();
          }
        };
        opened.onclose = () => {
          if (isDisposed) return;
          stopInput();
          onAttachment({ status: "detached" });
        };
      } catch (error) {
        if (!isDisposed) onAttachment({ status: "refused", message: errorMessage(error) });
      }
    };
    void attach();

    return () => {
      isDisposed = true;
      stopInput();
      resize.disconnect();
      input.dispose();
      host.removeEventListener("focusin", focus);
      host.removeEventListener("focusout", blur);
      send({ type: "close" });
      socket?.close();
    };
  }, [client, sessionId, attempt, isObserving, onAttachment, onInputRefused]);

  return <div ref={hostRef} data-feature="terminal-screen" className="min-h-0 flex-1 overflow-hidden bg-sunk p-2" />;
}

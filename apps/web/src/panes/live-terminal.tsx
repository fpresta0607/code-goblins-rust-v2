import { useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { message, useWorkspace } from "../workspace-state";
import { ErrorText } from "./shared";

/** Closing an attachment never kills the Herdr-owned session. Input is not buffered or replayed. */
export function LiveTerminal({
  id,
  observe,
  snapshot,
}: {
  id: string;
  observe: boolean;
  snapshot: () => void;
}) {
  const { api } = useWorkspace();
  const container = useRef<HTMLDivElement>(null);
  const [attempt, setAttempt] = useState(0);
  const [status, setStatus] = useState("Connecting…");
  const [error, setError] = useState("");
  const [detached, setDetached] = useState(false);
  useEffect(() => {
    const element = container.current;
    if (!element) return;
    let disposed = false;
    let socket: WebSocket | null = null;
    let writable = false;
    const terminal = new Terminal({
      cursorBlink: true,
      fontFamily: "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace",
      fontSize: 12,
      scrollback: 5000,
      allowProposedApi: false,
      disableStdin: true,
      theme: {
        background: "#0b1318",
        foreground: "#bed8cc",
        cursor: "#6ee7b7",
        selectionBackground: "#426e5e80",
        black: "#090e13",
        red: "#dd8a7e",
        green: "#89bf9f",
        yellow: "#c7ad7e",
        blue: "#83a8c6",
        magenta: "#b297c2",
        cyan: "#7fbab2",
        white: "#c5d8d3",
      },
    });
    const fit = new FitAddon();
    terminal.loadAddon(fit);
    terminal.open(element);
    fit.fit();
    setError("");
    setDetached(false);
    setStatus("Connecting…");
    const send = (value: unknown) => {
      if (socket?.readyState === WebSocket.OPEN)
        socket.send(JSON.stringify(value));
    };
    const input = terminal.onData((data) => {
      if (writable && !disposed) {
        if (new TextEncoder().encode(data).byteLength > 64 * 1024) {
          setError("This paste is larger than 64 KiB. Send a smaller input.");
          return;
        }
        send({ type: "input", data });
      }
    });
    const resize = new ResizeObserver(() => {
      if (
        disposed ||
        !writable ||
        element.clientWidth < 25 ||
        element.clientHeight < 25
      )
        return;
      const size = fit.proposeDimensions();
      if (!size || size.cols < 2 || size.rows < 1) return;
      if (terminal.cols !== size.cols || terminal.rows !== size.rows) {
        terminal.resize(size.cols, size.rows);
        send({ type: "resize", cols: size.cols, rows: size.rows });
      }
    });
    resize.observe(element);
    const focus = () => {
      if (writable) send({ type: "focus", focused: true });
    };
    const blur = () => {
      if (writable) send({ type: "focus", focused: false });
    };
    element.addEventListener("focusin", focus);
    element.addEventListener("focusout", blur);
    const connect = async () => {
      try {
        const ticket = await api.terminalTicket(
          id,
          terminal.cols,
          terminal.rows,
          observe,
        );
        if (disposed) return;
        if (
          ticket.protocol !== "goblins-terminal" ||
          ticket.path !==
            `/v2/sessions/${encodeURIComponent(id)}/terminal/ws` ||
          !/^[A-Za-z0-9._~-]+$/.test(ticket.ticket)
        )
          throw new Error(
            "The controller returned an invalid terminal attachment.",
          );
        const url = new URL(ticket.path, window.location.href);
        url.protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
        socket = new WebSocket(url, [
          ticket.protocol,
          `ticket.${ticket.ticket}`,
        ]);
        socket.binaryType = "arraybuffer";
        socket.onmessage = (event) => {
          if (disposed) return;
          if (event.data instanceof ArrayBuffer) {
            const data = new Uint8Array(event.data);
            terminal.write(data, () => {
              if (!disposed && data.byteLength)
                send({ type: "credit", bytes: data.byteLength });
            });
            return;
          }
          try {
            const notice = JSON.parse(String(event.data)) as {
              type?: string;
              cols?: number;
              rows?: number;
              message?: string;
              observe?: boolean;
              reason?: unknown;
            };
            if (notice.type === "ready") {
              writable = !ticket.observe && !observe && notice.observe !== true;
              terminal.options.disableStdin = !writable;
              setStatus(writable ? "Live terminal" : "Observe only");
            }
            if (
              ["ready", "size"].includes(notice.type || "") &&
              Number.isInteger(notice.cols) &&
              Number.isInteger(notice.rows) &&
              notice.cols! > 0 &&
              notice.cols! <= 1000 &&
              notice.rows! > 0 &&
              notice.rows! <= 1000
            )
              terminal.resize(notice.cols!, notice.rows!);
            if (notice.type === "closed") {
              writable = false;
              terminal.options.disableStdin = true;
              setDetached(true);
              setStatus("Detached");
              if (notice.message) setError(notice.message);
              else if (typeof notice.reason === "string")
                setError(notice.reason);
            }
          } catch {
            writable = false;
            terminal.options.disableStdin = true;
            setError(
              "An unexpected terminal notice was received. Input is paused.",
            );
            socket?.close();
          }
        };
        socket.onerror = () => {
          if (!disposed)
            setError(
              "The live terminal connection failed. Inspect a snapshot or reconnect explicitly.",
            );
        };
        socket.onclose = () => {
          writable = false;
          if (!disposed) {
            terminal.options.disableStdin = true;
            setDetached(true);
            setStatus("Detached");
          }
        };
      } catch (error) {
        if (!disposed) {
          setError(message(error));
          setDetached(true);
          setStatus("Detached");
        }
      }
    };
    void connect();
    return () => {
      disposed = true;
      writable = false;
      resize.disconnect();
      input.dispose();
      element.removeEventListener("focusin", focus);
      element.removeEventListener("focusout", blur);
      if (socket?.readyState === WebSocket.OPEN) send({ type: "close" });
      socket?.close();
      terminal.dispose();
    };
  }, [api, id, observe, attempt]);
  return (
    <div className="live-terminal">
      <div className="terminal-observation">
        <span>{status}</span>
        <span className="toolbar-spacer" />
        {detached && (
          <button onClick={() => setAttempt((value) => value + 1)}>
            Reconnect
          </button>
        )}
        <button onClick={snapshot}>Read snapshot</button>
      </div>
      <ErrorText>{error}</ErrorText>
      <div
        ref={container}
        className="xterm-host"
        aria-label="Live session terminal"
      />
    </div>
  );
}

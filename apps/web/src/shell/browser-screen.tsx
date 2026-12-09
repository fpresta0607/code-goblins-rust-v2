import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { BROWSER_PROTOCOL, readNotice, type BrowserClient, type Driver, type PointerAction } from "../browser-api";
import { socketUrl } from "../client";
import { LEAVE_KEY, type Control } from "../ui/browser/browser-types";
import { LivePage, type PageEvents } from "../ui/browser/live-page";
import { actingView, createBrowserLink, keyMessage, pageLabel, pointerMessage, ticketFailure, type BrowserLink, type BrowserStatus } from "./browser-model";
import { memberForChat, nameOrRole } from "./crew-model";
import { useShell } from "./shell-context";

type BrowserScreenProps = {
  client: BrowserClient;
  projectId: string;
  address: string;
  onStatus: (status: BrowserStatus) => void;
  onAddress: (address: string) => void;
};

export function BrowserScreen({ client, projectId, address, onStatus, onAddress }: BrowserScreenProps) {
  const { isPhone, crewSources } = useShell();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const controlRef = useRef<HTMLButtonElement>(null);
  const linkRef = useRef<BrowserLink | null>(null);
  const [hasFrame, setHasFrame] = useState(false);
  const [driver, setDriver] = useState<Driver | null>(null);
  const [control, setControl] = useState<Control>("watching");
  const [draft, setDraft] = useState("");
  const [refusal, setRefusal] = useState<string | null>(null);
  const canControl = !isPhone;

  useEffect(() => {
    let isDisposed = false;
    let hasPainted = false;
    let socket: WebSocket | null = null;
    const link = createBrowserLink((text) => {
      if (socket?.readyState === WebSocket.OPEN) socket.send(text);
    });
    linkRef.current = link;
    const stop = (message: string) => {
      onStatus({ kind: "refused", message });
      if (!socket) return;
      socket.onclose = null;
      socket.close();
    };
    const paint = (frame: ArrayBuffer) => {
      const refused = link.frame(frame.byteLength);
      if (refused) {
        stop(refused);
        return;
      }
      createImageBitmap(new Blob([frame], { type: "image/jpeg" })).then(
        (bitmap) => {
          const canvas = canvasRef.current;
          if (!isDisposed && canvas) canvas.getContext("2d")?.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
          bitmap.close();
          if (isDisposed) return;
          link.painted();
          if (hasPainted) return;
          hasPainted = true;
          setHasFrame(true);
          onStatus({ kind: "live" });
        },
        () => {
          if (!isDisposed) stop("Frame unreadable");
        },
      );
    };
    const attach = async () => {
      try {
        const ticket = await client.ticket(projectId);
        if (isDisposed) return;
        const opened = new WebSocket(socketUrl(ticket.path, window.location.href), [BROWSER_PROTOCOL, `ticket.${ticket.ticket}`]);
        socket = opened;
        opened.binaryType = "arraybuffer";
        opened.onmessage = (event: MessageEvent<unknown>) => {
          if (isDisposed) return;
          if (event.data instanceof ArrayBuffer) {
            paint(event.data);
            return;
          }
          const notice = typeof event.data === "string" ? readNotice(event.data) : null;
          if (!notice) {
            stop("Unexpected browser message");
            return;
          }
          link.receive(notice);
          const canvas = canvasRef.current;
          if (notice.type === "ready" && canvas) {
            canvas.width = notice.width;
            canvas.height = notice.height;
          }
          if (notice.type === "page") onAddress(notice.address);
          if (notice.type === "driver") {
            setDriver(notice);
            setControl(link.control);
          }
          if (notice.type === "refused" && link.control === "driving") {
            setDraft(notice.address);
            setRefusal(notice.reason);
          }
          if (notice.type === "closed") {
            opened.onclose = null;
            opened.close();
            onStatus({ kind: "closed", reason: notice.reason });
          }
        };
        opened.onclose = () => {
          if (!isDisposed) onStatus({ kind: "lost" });
        };
      } catch (error) {
        if (!isDisposed) onStatus(ticketFailure(error));
      }
    };
    void attach();
    return () => {
      isDisposed = true;
      link.release();
      linkRef.current = null;
      socket?.close();
    };
  }, [client, projectId, onStatus, onAddress]);

  useEffect(() => {
    if (canControl) return;
    linkRef.current?.release();
    setControl("watching");
  }, [canControl]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || control !== "driving") return;
    canvas.focus();
    const turn = (event: WheelEvent) => {
      const size = linkRef.current?.size;
      if (!size) return;
      event.preventDefault();
      linkRef.current?.input(pointerMessage("wheel", event, canvas.getBoundingClientRect(), size, { x: event.deltaX, y: event.deltaY }));
    };
    canvas.addEventListener("wheel", turn, { passive: false });
    return () => canvas.removeEventListener("wheel", turn);
  }, [control]);

  const point = (action: PointerAction) => (event: MouseEvent<HTMLCanvasElement>) => {
    const link = linkRef.current;
    if (link?.control !== "driving" || !link.size) return;
    link.input(pointerMessage(action, event, event.currentTarget.getBoundingClientRect(), link.size));
  };
  const press = (action: "down" | "up") => (event: KeyboardEvent<HTMLCanvasElement>) => {
    const link = linkRef.current;
    if (link?.control !== "driving") return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key !== LEAVE_KEY) link.input(keyMessage(action, event));
    else if (action === "down") controlRef.current?.focus();
  };
  const pageEvents: PageEvents = {
    onPointerDown: (event) => {
      if (linkRef.current?.control === "driving") event.currentTarget.setPointerCapture(event.pointerId);
    },
    onMouseDown: point("down"),
    onMouseUp: point("up"),
    onMouseMove: point("move"),
    onKeyDown: press("down"),
    onKeyUp: press("up"),
    onContextMenu: (event) => {
      if (linkRef.current?.control === "driving") event.preventDefault();
    },
  };

  const goblinFor = (chatId: string) => {
    const member = memberForChat(chatId, crewSources);
    return member && { name: nameOrRole(member), persona: member.persona, state: member.state };
  };
  const acting = driver && actingView(driver, goblinFor);
  const take = () => {
    linkRef.current?.take();
    setControl(linkRef.current?.control ?? "watching");
  };
  const release = () => {
    linkRef.current?.release();
    setControl("watching");
    setDraft("");
    setRefusal(null);
  };
  const open = () => {
    const refused = linkRef.current?.open(draft) ?? null;
    setRefusal(refused);
    if (refused === null) setDraft("");
  };

  return (
    <div className={hasFrame ? "flex min-h-0 flex-1 flex-col" : "hidden"}>
      <LivePage
        acting={acting}
        control={control}
        canControl={canControl}
        label={pageLabel(address, acting)}
        draft={draft}
        refusal={refusal}
        canvasRef={canvasRef}
        controlRef={controlRef}
        pageEvents={pageEvents}
        onTake={take}
        onRelease={release}
        onDraftChange={(next) => {
          setDraft(next);
          setRefusal(null);
        }}
        onOpen={open}
      />
    </div>
  );
}

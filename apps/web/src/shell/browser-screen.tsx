import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { BROWSER_PROTOCOL, MAX_TABS_EACH, readNotice, type BrowserClient, type GoTarget, type PointerAction } from "../browser-api";
import { socketUrl } from "../client";
import { AddressLine } from "../ui/browser/address-line";
import { LEAVE_KEY } from "../ui/browser/browser-types";
import { LivePage, type PageEvents } from "../ui/browser/live-page";
import { TabActions } from "../ui/browser/tab-actions";
import { TabList } from "../ui/browser/tab-list";
import {
  actingView,
  addressMark,
  createBrowserLink,
  goblinLookup,
  keyMessage,
  pageLabel,
  pointerMessage,
  tabOwner,
  tabRows,
  ticketFailure,
  type BrowserLink,
  type BrowserStatus,
  type LinkView,
} from "./browser-model";
import { useShell } from "./shell-context";

type BrowserScreenProps = {
  client: BrowserClient;
  projectId: string;
  openAddress: string | null;
  onOpened: () => void;
  onStatus: (status: BrowserStatus) => void;
};

const NO_TABS: LinkView = { control: "watching", tabs: [], shown: null, page: null, driver: null, canNavigate: false, ownTabCount: 0 };

export function BrowserScreen({ client, projectId, openAddress, onOpened, onStatus }: BrowserScreenProps) {
  const { isPhone, crewSources } = useShell();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const controlRef = useRef<HTMLButtonElement>(null);
  const fieldRef = useRef<HTMLInputElement>(null);
  const tabButtonRef = useRef<HTMLButtonElement>(null);
  const linkRef = useRef<BrowserLink | null>(null);
  const openRef = useRef(openAddress);
  const onOpenedRef = useRef(onOpened);
  const [view, setView] = useState<LinkView | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [refusal, setRefusal] = useState<string | null>(null);
  const [isTabListOpen, setIsTabListOpen] = useState(false);
  const [isMenuOpen, setIsMenuOpen] = useState(false);
  const canControl = !isPhone;
  const shownView = view ?? NO_TABS;
  const isInteractive = canControl && shownView.canNavigate;

  useEffect(() => {
    onOpenedRef.current = onOpened;
  });

  useEffect(() => {
    let isDisposed = false;
    let hasTabs = false;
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
          if (!isDisposed) link.painted();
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
          const shownBefore = link.view().shown?.id ?? null;
          link.receive(notice);
          const after = link.view();
          const canvas = canvasRef.current;
          if (notice.type === "ready" && canvas) {
            canvas.width = notice.width;
            canvas.height = notice.height;
          }
          if (notice.type === "tabs" && (after.shown?.id ?? null) !== shownBefore) {
            setDraft(null);
            setRefusal(null);
          }
          if (notice.type === "tabs" && !hasTabs) {
            hasTabs = true;
            onStatus({ kind: "live" });
            const address = openRef.current;
            openRef.current = null;
            if (address !== null) {
              setRefusal(link.newTab(address));
              onOpenedRef.current();
            }
          }
          if (notice.type === "refused") {
            setRefusal(notice.reason);
            if (after.canNavigate || after.shown === null) setDraft(notice.address);
          }
          if (notice.type === "closed") {
            opened.onclose = null;
            opened.close();
            onStatus({ kind: "closed", reason: notice.reason });
          }
          setView(after);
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
  }, [client, projectId, onStatus]);

  useEffect(() => {
    const link = linkRef.current;
    if (canControl || !link) return;
    link.release();
    setView(link.view());
  }, [canControl]);

  const control = shownView.control;
  useEffect(() => {
    if (control === "driving") canvasRef.current?.focus();
  }, [control]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !isInteractive) return;
    const turn = (event: WheelEvent) => {
      const size = linkRef.current?.size;
      if (!size) return;
      event.preventDefault();
      linkRef.current?.input(pointerMessage("wheel", event, canvas.getBoundingClientRect(), size, { x: event.deltaX, y: event.deltaY }));
    };
    canvas.addEventListener("wheel", turn, { passive: false });
    return () => canvas.removeEventListener("wheel", turn);
  }, [isInteractive]);

  const act = (change: (link: BrowserLink) => void) => {
    const link = linkRef.current;
    if (!link) return;
    change(link);
    setView(link.view());
  };
  const point = (action: PointerAction) => (event: MouseEvent<HTMLCanvasElement>) => {
    const size = linkRef.current?.size;
    if (!isInteractive || !size) return;
    linkRef.current?.input(pointerMessage(action, event, event.currentTarget.getBoundingClientRect(), size));
  };
  const press = (action: "down" | "up") => (event: KeyboardEvent<HTMLCanvasElement>) => {
    if (!isInteractive) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key !== LEAVE_KEY) linkRef.current?.input(keyMessage(action, event));
    else if (action === "down") (control === "driving" ? controlRef : fieldRef).current?.focus();
  };
  const pageEvents: PageEvents = {
    onPointerDown: (event) => {
      if (isInteractive) event.currentTarget.setPointerCapture(event.pointerId);
    },
    onMouseDown: point("down"),
    onMouseUp: point("up"),
    onMouseMove: point("move"),
    onKeyDown: press("down"),
    onKeyUp: press("up"),
    onContextMenu: (event) => {
      if (isInteractive) event.preventDefault();
    },
  };

  const goblinFor = goblinLookup(crewSources);
  const { shown, page, driver } = shownView;
  const owner = shown && tabOwner(shown, goblinFor);
  const acting = shown?.owner === "goblin" ? actingView(driver ?? { type: "driver", tab: shown.id, who: "nobody", chat_id: null, tool: null, refused: 0 }, goblinFor) : null;
  const address = page?.address ?? shown?.address ?? "";
  const isEditable = shownView.canNavigate || shown === null;
  const go = (to: GoTarget) => {
    act((link) => link.go(to));
    setIsMenuOpen(false);
  };
  const leaveTabList = () => {
    setIsTabListOpen(false);
    tabButtonRef.current?.focus();
  };

  return (
    <div className={view ? "flex min-h-0 flex-1 flex-col" : "hidden"}>
      <LivePage
        addressLine={
          <AddressLine
            tabCount={shownView.tabs.length}
            isTabListOpen={isTabListOpen}
            owner={owner}
            value={draft ?? address}
            isEditable={isEditable}
            canBack={shownView.canNavigate && page?.can_back === true}
            canForward={shownView.canNavigate && page?.can_forward === true}
            canReload={shownView.canNavigate}
            isFolded={isPhone}
            isMenuOpen={isMenuOpen}
            mark={addressMark(page)}
            refusal={refusal}
            fieldRef={fieldRef}
            tabButtonRef={tabButtonRef}
            onTabs={() => {
              setIsTabListOpen((isOpen) => !isOpen);
              setIsMenuOpen(false);
            }}
            onMenu={() => setIsMenuOpen((isOpen) => !isOpen)}
            onGo={go}
            onChange={(next) => {
              setDraft(next);
              setRefusal(null);
            }}
            onOpen={() => {
              const refused = linkRef.current?.open(draft ?? address) ?? null;
              setRefusal(refused);
              if (refused === null) setDraft(null);
            }}
            onRevert={() => {
              setDraft(null);
              setRefusal(null);
            }}
          />
        }
        tabList={
          isTabListOpen && (
            <TabList
              rows={tabRows(shownView.tabs, shown?.id ?? null, goblinFor)}
              canOpenTab={shownView.ownTabCount < MAX_TABS_EACH}
              onShow={(id) => {
                act((link) => link.showTab(id));
                leaveTabList();
              }}
              onCloseTab={(id) => act((link) => link.closeTab(id))}
              onNewTab={() => {
                setRefusal(linkRef.current?.newTab() ?? null);
                leaveTabList();
              }}
              onLeave={leaveTabList}
            />
          )
        }
        acting={acting}
        actions={
          <TabActions
            control={control}
            canControl={canControl}
            canOpenInMyTab={shownView.ownTabCount < MAX_TABS_EACH}
            controlRef={controlRef}
            onTake={() => act((link) => link.take())}
            onRelease={() => {
              act((link) => link.release());
              setDraft(null);
              setRefusal(null);
            }}
            onOpenInMyTab={() => setRefusal(linkRef.current?.openInMyTab() ?? null)}
          />
        }
        hasTab={shown !== null}
        onNewTab={shownView.ownTabCount < MAX_TABS_EACH ? () => setRefusal(linkRef.current?.newTab() ?? null) : undefined}
        isNarrow={!canControl}
        isInteractive={isInteractive}
        label={pageLabel(address, owner ?? { kind: "you" }, acting)}
        canvasRef={canvasRef}
        pageEvents={pageEvents}
      />
    </div>
  );
}

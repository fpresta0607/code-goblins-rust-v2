import { useEffect, useRef } from "react";
import { pageLabel } from "../shell/browser-model";
import { AddressLine } from "../ui/browser/address-line";
import { BrowserLine } from "../ui/browser/browser-line";
import type { ActingView, BrowserLineView, Control, TabOwnerView, TabRowView } from "../ui/browser/browser-types";
import { LivePage } from "../ui/browser/live-page";
import { TabActions } from "../ui/browser/tab-actions";
import { TabList } from "../ui/browser/tab-list";
import { noop } from "./fixtures";
import samplePage from "./sample-page.jpg";
import { StateTile } from "./state-tile";

export type ShownTab = {
  owner: TabOwnerView | null;
  address: string;
  acting: ActingView | null;
  control: Control;
  canControl: boolean;
  draft?: string;
  refusal?: string;
  mark?: string | null;
  tabs?: readonly TabRowView[];
  isTabListOpen?: boolean;
  isMenuOpen?: boolean;
};

type BrowserStateProps = { detail: string } & ({ line: BrowserLineView; tab?: never } | { tab: ShownTab; line?: never });

export function BrowserState({ detail, line, tab }: BrowserStateProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let isGone = false;
    void fetch(samplePage)
      .then((response) => response.blob())
      .then((blob) => createImageBitmap(blob))
      .then((bitmap) => {
        if (!isGone) {
          canvas.width = bitmap.width;
          canvas.height = bitmap.height;
          canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
        }
        bitmap.close();
      });
    return () => {
      isGone = true;
    };
  }, []);

  const isOwn = tab?.owner?.kind === "you";
  const isEditable = tab !== undefined && (isOwn || tab.owner === null || tab.control === "driving");
  const canNavigate = tab !== undefined && tab.owner !== null && isEditable;
  const tabCount = tab?.tabs?.length ?? (tab?.owner ? 2 : 0);

  return (
    <StateTile isBare icon="globe" name="Browser" detail={detail}>
      {line && <BrowserLine line={line} onReconnect={noop} />}
      {tab && (
        <LivePage
          addressLine={
            <AddressLine
              tabCount={tabCount}
              isTabListOpen={tab.isTabListOpen ?? false}
              owner={tab.owner}
              value={tab.draft ?? tab.address}
              isEditable={isEditable}
              canBack={canNavigate}
              canForward={false}
              canReload={canNavigate}
              isFolded={!tab.canControl}
              isMenuOpen={tab.isMenuOpen ?? false}
              mark={tab.mark ?? null}
              refusal={tab.refusal ?? null}
              onTabs={noop}
              onMenu={noop}
              onGo={noop}
              onChange={noop}
              onOpen={noop}
              onRevert={noop}
            />
          }
          tabList={tab.isTabListOpen && <TabList rows={tab.tabs ?? []} canOpenTab onShow={noop} onCloseTab={noop} onNewTab={noop} onLeave={noop} />}
          acting={tab.acting}
          actions={<TabActions control={tab.control} canControl={tab.canControl} canOpenInMyTab onTake={noop} onRelease={noop} onOpenInMyTab={noop} />}
          hasTab={tab.owner !== null}
          onNewTab={noop}
          isNarrow={!tab.canControl}
          isInteractive={tab.canControl && canNavigate}
          label={pageLabel(tab.address, tab.owner ?? { kind: "you" }, tab.acting)}
          canvasRef={canvasRef}
          pageEvents={{}}
        />
      )}
    </StateTile>
  );
}

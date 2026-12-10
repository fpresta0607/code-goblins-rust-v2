import { useState } from "react";
import { applyTheme, persistTheme, readTheme, type Theme } from "../theme";
import { BrowserSection } from "./browser-section";
import { CardsSection } from "./cards-section";
import { CommandCenterScene } from "./command-center-scene";
import { ComposerSection } from "./composer-section";
import { ConnectionsSection } from "./connections-section";
import { ControlsSection } from "./controls-section";
import { EmptyStates } from "./empty-states";
import { FilesSection } from "./files-section";
import { FramesSection } from "./frames-section";
import { GitSection } from "./git-section";
import { GoblinsSection } from "./goblins-section";
import { FirstLaunchScene } from "./first-launch-scene";
import { HomeScene } from "./home-scene";
import { LauncherScene } from "./launcher-scene";
import { PlanProposalScene } from "./plan-proposal-scene";
import { PlanReviewScene } from "./plan-review-scene";
import { PlanSection } from "./plan-section";
import { QuestsSection } from "./quests-section";
import { SessionScene } from "./session-scene";
import { SettingsSection } from "./settings-section";
import { StreamDetailSection } from "./stream-detail-section";
import { StreamSection } from "./stream-section";
import { TerminalSection } from "./terminal-section";
import { TileSection } from "./tile-section";
import { TokensSection } from "./tokens-section";
import { TrainSection } from "./train-section";
import { GallerySection } from "./gallery-section";

const THEMES: readonly { theme: Theme; label: string }[] = [
  { theme: "night", label: "Night" },
  { theme: "light", label: "Light" },
];

export function Gallery() {
  const [theme, setTheme] = useState<Theme>(() => {
    const stored = readTheme(localStorage);
    applyTheme(stored, document.documentElement);
    return stored;
  });

  const chooseTheme = (next: Theme) => {
    applyTheme(next, document.documentElement);
    persistTheme(next, localStorage);
    setTheme(next);
  };

  return (
    <div data-feature="gallery" className="ui grid min-h-screen grid-cols-1 content-start gap-8 bg-canvas p-8 font-body text-sm text-text">
      <header className="flex items-center justify-between gap-6">
        <h1 className="font-display text-xl">Gallery</h1>
        <div className="flex gap-2" role="group" aria-label="Theme">
          {THEMES.map((option) => (
            <button
              key={option.theme}
              type="button"
              aria-pressed={theme === option.theme}
              onClick={() => chooseTheme(option.theme)}
              className="rounded-control px-3 py-1 text-text hover:bg-tint aria-pressed:bg-tint aria-pressed:font-semibold"
            >
              {option.label}
            </button>
          ))}
        </div>
      </header>

      <TokensSection />
      <GoblinsSection />
      <ControlsSection />
      <EmptyStates />
      <FramesSection />
      <StreamSection />
      <StreamDetailSection />
      <ComposerSection />
      <CardsSection />
      <TrainSection />
      <TileSection />
      <PlanSection />
      <QuestsSection />
      <GallerySection id="scenes" title="Scenes">
        <FirstLaunchScene />
        <HomeScene waitingCount={1} />
        <HomeScene waitingCount={0} />
        <SessionScene />
        <CommandCenterScene />
        <PlanReviewScene />
        <PlanProposalScene />
        <LauncherScene />
      </GallerySection>
      <SettingsSection />
      <TerminalSection />
      <BrowserSection />
      <ConnectionsSection />
      <FilesSection />
      <GitSection />
    </div>
  );
}

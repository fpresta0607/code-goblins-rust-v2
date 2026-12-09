import { Icon } from "../Icon";
import { ChoiceRow, OFF_ON, type TwoChoices } from "../ui/choice-row";
import { HarnessMark } from "../ui/harness-mark";
import { IconButton } from "../ui/icon-button";
import { Keycap } from "../ui/keycap";
import { Pick } from "../ui/pick";
import { PixelHeading } from "../ui/pixel-heading";
import { GlyphKey } from "../ui/glyph-key";
import { StateMark } from "../ui/state-mark";
import { TextButton } from "../ui/text-button";
import { ALL_STATES, noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";

const THEMES: TwoChoices<string> = [
  { value: "night", label: "Night" },
  { value: "light", label: "Light" },
];

export function ControlsSection() {
  return (
    <GallerySection id="controls" title="Controls">
      <GalleryGroup title="Pixel heading">
        <div className="grid gap-2">
          <PixelHeading size="lg">Goblins</PixelHeading>
          <PixelHeading size="xl">Quest complete</PixelHeading>
          <PixelHeading size="hero">What are we building?</PixelHeading>
        </div>
      </GalleryGroup>

      <GalleryGroup title="Keycap">
        <div className="flex flex-wrap items-center gap-2">
          <Keycap onClick={noop}>Open</Keycap>
          <Keycap icon="send" onClick={noop}>
            Send
          </Keycap>
          <Keycap icon="merge" onClick={noop}>
            Merge
          </Keycap>
          <Keycap icon="inbox" count={3} onClick={noop}>
            Command Center
          </Keycap>
          <Keycap isLarge icon="inbox" count={1} onClick={noop}>
            Command Center
          </Keycap>
          <Keycap icon="send" disabled>
            Send
          </Keycap>
        </div>
      </GalleryGroup>

      <GalleryGroup title="Icon button">
        <div className="flex flex-wrap items-center gap-2">
          <IconButton icon="attach" label="Attach" onClick={noop} />
          <IconButton isStrong icon="mic" label="Dictate" onClick={noop} />
          <IconButton icon="pause" label="Pause" onClick={noop} />
          <GlyphKey glyph="send" label="Send" onClick={noop} />
          <GlyphKey glyph="send" label="Send empty" disabled />
          <GlyphKey glyph="stop" label="Stop" onClick={noop} />
          <GlyphKey glyph="now" label="Send now" onClick={noop} />
          <GlyphKey glyph="confirm" label="Save" onClick={noop} />
          <IconButton isLarge isStrong icon="attach" label="Attach large" onClick={noop} />
          <IconButton icon="close" label="Close" disabled />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Pick and text button">
        <div className="flex flex-wrap items-center gap-2">
          <Pick lead={<Icon name="repo" />} label="Repository" value="atlas" onClick={noop} />
          <Pick lead={<HarnessMark harness="claude" />} label="Model" value="Opus 5.5" note="high" onClick={noop} />
          <Pick lead={<HarnessMark harness="codex" />} label="Harness" value="Codex" onClick={noop} />
          <Pick lead={<HarnessMark harness="pi" />} label="Harness" value="Pi" onClick={noop} />
          <Pick lead={<HarnessMark harness="vercel" />} label="Provider" value="Vercel" onClick={noop} />
          <Pick lead={<Icon name="shield" />} label="Permissions" value="Ask first" disabled />
          <TextButton onClick={noop}>Skip</TextButton>
          <TextButton onClick={noop}>Send back</TextButton>
        </div>
      </GalleryGroup>

      <GalleryGroup title="Choice row">
        <div className="grid max-w-measure gap-1">
          <ChoiceRow icon="moon" label="Theme" choices={THEMES} value="night" onChoose={noop} />
          <ChoiceRow icon="moon" label="Theme" choices={THEMES} value="light" onChoose={noop} />
          <ChoiceRow icon="image" label="Quiet shows" choices={OFF_ON} value={false} onChoose={noop} />
          <ChoiceRow icon="refresh" label="Auto update" choices={OFF_ON} value onChoose={noop} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="State mark">
        <ul className="flex flex-wrap gap-x-6 gap-y-3">
          {ALL_STATES.map((entry) => (
            <li key={entry.state} className="flex items-center gap-2 text-xs text-muted">
              <span className="grid size-control-md place-items-center">
                <StateMark state={entry.state} />
              </span>
              {entry.label}
            </li>
          ))}
        </ul>
      </GalleryGroup>
    </GallerySection>
  );
}

export const SPRITE_SIZE = 16;
/** One tick of the sprite clock: eight frames a second. A frame is held for a whole number of ticks. */
export const SPRITE_TICK_MS = 125;

export const SPRITE_TONES = ["skin", "shade", "ink", "glow"] as const;
export type SpriteTone = (typeof SPRITE_TONES)[number];

export const GOBLIN_ACTIVITIES = ["thinking", "reading", "running", "searching", "waiting", "done", "failed", "idle"] as const;
export type GoblinActivity = (typeof GOBLIN_ACTIVITIES)[number];

/** SPRITE_SIZE rows of SPRITE_SIZE marks: s is skin, d is shade, v is ink, e is glow, a dot is empty. */
export type SpriteFrame = readonly string[];
export type SpriteStep = { frame: SpriteFrame; ticks: number };
/** A loop plays its steps in order. One that plays once rests on its last frame, which is also its still. */
export type SpriteLoop = { steps: readonly SpriteStep[]; isOnce: boolean; still: number };

const TONE_BY_MARK: Readonly<Record<string, SpriteTone>> = { s: "skin", d: "shade", v: "ink", e: "glow" };

type Part = { x: number; y: number; rows: readonly string[] };

// The goblin stands on row 14 with its middle on column 7. Rows 0 to 2 are headroom for the hop.
const AXIS = 7;
const HEAD: Part = { x: 4, y: 3, rows: [".sssss.", "sssssss", "sssssss", "svvvvvs", "svvvvvs", "svvvvvs", ".sssss."] };
const LID: Part = { x: 5, y: 6, rows: ["sssss"] };
const TORSO: Part = { x: 6, y: 10, rows: ["ddd", "ddd", "ddd"] };

// The left ear. The right ear is its mirror.
const EARS = {
  perk: { x: 1, y: 4, rows: ["s..", "ss.", ".ss", ".ss"] },
  rest: { x: 1, y: 5, rows: ["s..", "sss", ".ss"] },
  flat: { x: 1, y: 6, rows: ["sss", ".ss"] },
  down: { x: 1, y: 6, rows: [".ss", "sss", "s.."] },
} as const satisfies Record<string, Part>;
type Ear = keyof typeof EARS;

// Where the left eye sits, as a step from the middle of the visor. The right eye is two cells to its right.
const EYES = {
  center: [0, 0],
  left: [-1, 0],
  right: [1, 0],
  up: [0, -1],
  down: [0, 1],
  downLeft: [-1, 1],
  downRight: [1, 1],
  shut: null,
} as const satisfies Record<string, readonly [number, number] | null>;
type Eyes = keyof typeof EYES;

// The right arm, from the shoulder at column 9, row 10. The left arm is its mirror.
const ARMS = {
  hang: { x: 9, y: 10, rows: ["s", "s"] },
  hip: { x: 9, y: 10, rows: ["s.", ".s", "s."] },
  out: { x: 9, y: 10, rows: ["ss"] },
  raise: { x: 9, y: 9, rows: [".s", "s."] },
  cheer: { x: 9, y: 8, rows: ["..s", ".s.", "s.."] },
  low: { x: 9, y: 10, rows: ["s.", ".s"] },
  strike: { x: 9, y: 10, rows: ["s.", ".s", ".s"] },
  pull: { x: 9, y: 10, rows: ["sss"] },
  reach: { x: 9, y: 10, rows: ["ssss"] },
} as const satisfies Record<string, Part>;
type Arm = keyof typeof ARMS;

const LEGS = {
  stand: { x: 5, y: 13, rows: [".s.s.", "ss.ss"] },
  toe: { x: 5, y: 13, rows: [".s.ss", "ss.s."] },
  tuck: { x: 5, y: 13, rows: ["ss.ss"] },
  long: { x: 5, y: 13, rows: [".s.s.", ".s.s.", "ss.ss"] },
} as const satisfies Record<string, Part>;
type Legs = keyof typeof LEGS;

type Pose = {
  /** Cells the whole goblin is off the ground. */
  lift?: number;
  /** Cells the head and shoulders sink into the body. */
  sink?: number;
  /** Cells the head leans to the right. */
  lean?: number;
  eyes?: Eyes;
  isLidded?: boolean;
  ears?: Ear | readonly [Ear, Ear];
  arms?: readonly [Arm, Arm];
  legs?: Legs;
  /** What the goblin works with. It never moves with the body. */
  prop?: Part;
  ticks: number;
};

function mirror(part: Part): Part {
  const width = part.rows[0].length;
  return { x: 2 * AXIS - (part.x + width - 1), y: part.y, rows: part.rows.map((row) => [...row].reverse().join("")) };
}

function draw(grid: string[][], part: Part, dx: number, dy: number): void {
  part.rows.forEach((row, rowIndex) => {
    [...row].forEach((mark, columnIndex) => {
      if (mark !== ".") grid[part.y + rowIndex + dy][part.x + columnIndex + dx] = mark;
    });
  });
}

function composeFrame(pose: Pose): SpriteFrame {
  const grid = Array.from({ length: SPRITE_SIZE }, () => Array.from({ length: SPRITE_SIZE }, () => "."));
  const bodyDy = -(pose.lift ?? 0);
  const headDy = bodyDy + (pose.sink ?? 0);
  const headDx = pose.lean ?? 0;
  const [leftEar, rightEar] = typeof pose.ears === "string" ? [pose.ears, pose.ears] : (pose.ears ?? ["rest", "rest"]);
  const [leftArm, rightArm] = pose.arms ?? ["hang", "hang"];
  const eyes = EYES[pose.eyes ?? "center"];

  draw(grid, LEGS[pose.legs ?? "stand"], 0, bodyDy);
  draw(grid, TORSO, 0, bodyDy);
  draw(grid, HEAD, headDx, headDy);
  if (pose.isLidded) draw(grid, LID, headDx, headDy);
  draw(grid, EARS[leftEar], headDx, headDy);
  draw(grid, mirror(EARS[rightEar]), headDx, headDy);
  if (eyes) draw(grid, { x: 6 + eyes[0], y: 7 + eyes[1], rows: ["e.e"] }, headDx, headDy);
  if (pose.prop) draw(grid, pose.prop, 0, 0);
  draw(grid, mirror(ARMS[leftArm]), 0, headDy);
  draw(grid, ARMS[rightArm], 0, headDy);
  return grid.map((row) => row.join(""));
}

/** A lit page held at the right. Its lines are three and two marks: d once read, v not yet. */
function page(firstLine: string, secondLine: string): Part {
  return { x: 11, y: 8, rows: ["eeee.", `e${firstLine}e`, "eeeee", `e${secondLine}ee`, "eeeee"] };
}
const PAGE_TURNING: Part = { x: 11, y: 8, rows: ["ee.", "eve", "eee", "eve", "eee"] };

/** A terminal on a stand at the right. A line is five marks: d a character, e the cursor, v nothing. */
function terminal(typedLine: string, sentLine = "vvvvv"): Part {
  return { x: 10, y: 9, rows: [".ddddd", `.${sentLine}`, `.${typedLine}`, ".vvvvv", "dddddd", "..ddd."] };
}

/** The thing the goblin reaches for, as one lit cell. */
function find(x: number, y = 10): Part {
  return { x, y, rows: ["e"] };
}

const POSES: Readonly<Record<GoblinActivity, { poses: readonly Pose[]; isOnce?: boolean; still: number }>> = {
  // Looks left, looks right, looks up, and the left ear twitches.
  thinking: {
    still: 5,
    poses: [
      { ticks: 3 },
      { eyes: "left", ticks: 4 },
      { ticks: 1 },
      { eyes: "right", ticks: 4 },
      { eyes: "up", ticks: 2 },
      { eyes: "up", ears: ["perk", "rest"], ticks: 1 },
      { eyes: "up", ears: ["flat", "rest"], ticks: 1 },
      { eyes: "up", ticks: 3 },
    ],
  },
  // The eyes scan two lines of a page, each word dimming as it is read, then the page turns.
  reading: {
    still: 1,
    poses: [
      { eyes: "downLeft", arms: ["hang", "low"], prop: page("dvv", "vv"), ticks: 2 },
      { eyes: "down", arms: ["hang", "low"], prop: page("ddv", "vv"), ticks: 2 },
      { eyes: "downRight", arms: ["hang", "low"], prop: page("ddd", "vv"), ticks: 2 },
      { eyes: "downLeft", arms: ["hang", "low"], prop: page("ddd", "dv"), ticks: 2 },
      { eyes: "down", arms: ["hang", "low"], prop: page("ddd", "dd"), ticks: 3 },
      { eyes: "shut", arms: ["hang", "low"], ears: ["rest", "perk"], prop: PAGE_TURNING, ticks: 1 },
      { eyes: "down", arms: ["hang", "low"], prop: page("vvv", "vv"), ticks: 1 },
    ],
  },
  // The cursor blinks, two keys are tapped and each leaves a character, then a third tap sends the line up.
  running: {
    still: 3,
    poses: [
      { eyes: "right", arms: ["hang", "low"], prop: terminal("evvvv"), ticks: 2 },
      { eyes: "right", arms: ["hang", "low"], prop: terminal("vvvvv"), ticks: 2 },
      { eyes: "right", arms: ["hang", "raise"], prop: terminal("evvvv"), ticks: 1 },
      { eyes: "right", arms: ["hang", "strike"], prop: terminal("devvv"), ticks: 1 },
      { eyes: "right", arms: ["hang", "raise"], prop: terminal("devvv"), ticks: 1 },
      { eyes: "right", arms: ["hang", "strike"], prop: terminal("ddevv"), ticks: 1 },
      { eyes: "right", arms: ["hang", "low"], ears: ["rest", "perk"], prop: terminal("ddevv"), ticks: 1 },
      { eyes: "right", arms: ["hang", "raise"], prop: terminal("ddvvv"), ticks: 1 },
      { eyes: "right", arms: ["hang", "strike"], prop: terminal("evvvv", "ddvvv"), ticks: 1 },
    ],
  },
  // Leans back, reaches out, pulls the find in, pockets it, and the next one drifts into view.
  searching: {
    still: 2,
    poses: [
      { eyes: "right", prop: find(13), ticks: 2 },
      { eyes: "right", lean: -1, ears: "perk", prop: find(13), ticks: 1 },
      { eyes: "right", lean: 1, ears: "flat", arms: ["hang", "reach"], prop: find(13), ticks: 2 },
      { eyes: "right", arms: ["hang", "pull"], prop: find(12), ticks: 1 },
      { eyes: "downRight", arms: ["hang", "out"], prop: find(11), ticks: 1 },
      { eyes: "down", prop: find(8, 11), ticks: 1 },
      { ears: "perk", prop: find(15), ticks: 1 },
      { eyes: "right", prop: find(14), ticks: 1 },
    ],
  },
  // Looks straight out, hands on hips, and taps a foot twice.
  waiting: {
    still: 1,
    poses: [
      { arms: ["hip", "hip"], ticks: 3 },
      { arms: ["hip", "hip"], legs: "toe", ticks: 1 },
      { arms: ["hip", "hip"], ears: ["rest", "perk"], ticks: 1 },
      { arms: ["hip", "hip"], ticks: 1 },
      { arms: ["hip", "hip"], legs: "toe", ticks: 1 },
      { arms: ["hip", "hip"], ears: ["rest", "perk"], ticks: 1 },
      { arms: ["hip", "hip"], eyes: "shut", ticks: 1 },
    ],
  },
  // Crouches, hops with both arms up, lands with a squash, and rests with one arm raised.
  done: {
    isOnce: true,
    still: 8,
    poses: [
      { ticks: 1 },
      { sink: 1, ears: "perk", arms: ["out", "out"], ticks: 2 },
      { lift: 1, legs: "long", ears: "flat", arms: ["raise", "raise"], ticks: 1 },
      { lift: 2, legs: "tuck", ears: "flat", eyes: "up", arms: ["cheer", "cheer"], ticks: 2 },
      { lift: 1, ears: "perk", arms: ["cheer", "cheer"], ticks: 1 },
      { ears: "perk", arms: ["raise", "raise"], ticks: 1 },
      { sink: 1, ears: "perk", arms: ["out", "out"], ticks: 1 },
      { ears: "flat", arms: ["hang", "raise"], ticks: 1 },
      { arms: ["hang", "cheer"], ticks: 1 },
    ],
  },
  // Startles, then the ears fall, the head sinks, and it rests slumped after one slow blink.
  failed: {
    isOnce: true,
    still: 6,
    poses: [
      { ticks: 1 },
      { eyes: "up", ears: "perk", ticks: 1 },
      { ears: "flat", ticks: 1 },
      { ears: "down", eyes: "down", ticks: 1 },
      { sink: 1, ears: "down", eyes: "down", isLidded: true, ticks: 3 },
      { sink: 1, ears: "down", eyes: "shut", isLidded: true, ticks: 2 },
      { sink: 1, ears: "down", eyes: "down", isLidded: true, ticks: 1 },
    ],
  },
  // Breathes: the head sinks one cell and rises again, the ears a frame behind, with one blink.
  idle: {
    still: 0,
    poses: [
      { ticks: 6 },
      { eyes: "shut", ticks: 1 },
      { ticks: 3 },
      { sink: 1, ears: "perk", ticks: 1 },
      { sink: 1, ticks: 8 },
      { ears: "flat", ticks: 1 },
    ],
  },
};

function buildLoop(activity: GoblinActivity): SpriteLoop {
  const { poses, isOnce = false, still } = POSES[activity];
  return { steps: poses.map((pose) => ({ frame: composeFrame(pose), ticks: pose.ticks })), isOnce, still };
}

export const GOBLIN_LOOPS: Readonly<Record<GoblinActivity, SpriteLoop>> = {
  thinking: buildLoop("thinking"),
  reading: buildLoop("reading"),
  running: buildLoop("running"),
  searching: buildLoop("searching"),
  waiting: buildLoop("waiting"),
  done: buildLoop("done"),
  failed: buildLoop("failed"),
  idle: buildLoop("idle"),
};

export function loopTicks(loop: SpriteLoop): number {
  return loop.steps.reduce((total, step) => total + step.ticks, 0);
}

/** When each frame starts, as a fraction of the loop. */
export function frameStarts(loop: SpriteLoop): number[] {
  const total = loopTicks(loop);
  let elapsed = 0;
  return loop.steps.map((step) => {
    const start = elapsed / total;
    elapsed += step.ticks;
    return start;
  });
}

/** The cells that differ between two frames. */
export function changedCells(before: SpriteFrame, after: SpriteFrame): number {
  let count = 0;
  before.forEach((row, rowIndex) => {
    [...row].forEach((mark, columnIndex) => {
      if (after[rowIndex]?.[columnIndex] !== mark) count += 1;
    });
  });
  return count;
}

/**
 * Frames laid side by side as one strip, each tone as one SVG path of whole-cell rectangles.
 * The strip is SPRITE_SIZE units tall and SPRITE_SIZE units wide for every frame.
 */
export function stripPaths(frames: readonly SpriteFrame[]): Record<SpriteTone, string> {
  const paths: Record<SpriteTone, string> = { skin: "", shade: "", ink: "", glow: "" };
  frames.forEach((frame, frameIndex) => {
    frame.forEach((row, y) => {
      let start = 0;
      while (start < row.length) {
        let end = start + 1;
        while (end < row.length && row[end] === row[start]) end += 1;
        const tone = TONE_BY_MARK[row[start]];
        if (tone) paths[tone] += `M${frameIndex * SPRITE_SIZE + start} ${y}h${end - start}v1h${start - end}z`;
        start = end;
      }
    });
  });
  return paths;
}

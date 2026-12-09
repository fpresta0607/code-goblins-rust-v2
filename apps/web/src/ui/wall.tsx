import { joinClasses } from "./join-classes";

export type Scene = "regular" | "working" | "afk";

const SCENE_CLASSES: Readonly<Record<Scene, string>> = { regular: "wall-regular", working: "wall-working", afk: "wall-afk" };

export function Wall({ scene, isVeiled }: { scene: Scene; isVeiled: boolean }) {
  return <div aria-hidden="true" data-feature="wall" data-scene={scene} className={joinClasses("wall", SCENE_CLASSES[scene], isVeiled && "wall-veiled")} />;
}

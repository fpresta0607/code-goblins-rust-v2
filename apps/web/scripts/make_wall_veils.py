import hashlib
import json
import re
from pathlib import Path

import numpy as np
from PIL import Image

WEB = Path(__file__).resolve().parents[1]
BACKGROUNDS = WEB / "src" / "assets" / "roster" / "backgrounds"
TOKENS = WEB / "src" / "styles" / "tokens.css"
RECORD = BACKGROUNDS / "walls.json"
SCENES = ("workshop-regular", "workshop-working", "workshop-afk")
CELL_PX = 16
REACH_CELLS = 2
TEXT_CONTRAST = 4.6
WALL_INKS = ("--color-text", "--color-muted", "--color-working", "--color-waiting", "--color-danger", "--color-compacting")
STRENGTH_STEPS = 101


def token_values(text: str, theme: str) -> dict[str, str]:
    values = {}
    for selector in (":root",) if theme == "night" else (":root", '[data-theme="light"]'):
        body = text[text.index(selector + " {"):]
        body = body[body.index("{") + 1:body.index("}")]
        values.update(dict(re.findall(r"(--[\w-]+)\s*:\s*([^;]+);", body)))
    return values


def resolved(values: dict[str, str], name: str) -> str:
    value = values[name].strip()
    while value.startswith("var("):
        value = values[value[4:-1].strip()].strip()
    return value


def token_color(values: dict[str, str], name: str) -> tuple[int, int, int]:
    value = resolved(values, name)
    if not re.fullmatch(r"#[0-9a-fA-F]{6}", value):
        raise ValueError(f"{name} is {value}, not a six-digit hex color")
    return tuple(int(value[index:index + 2], 16) for index in (1, 3, 5))


def token_share(values: dict[str, str], name: str) -> float:
    value = resolved(values, name)
    if not re.fullmatch(r"\d+%", value):
        raise ValueError(f"{name} is {value}, not a whole percentage")
    return int(value[:-1]) / 100


def luminance(rgb: np.ndarray) -> np.ndarray:
    channels = rgb / 255.0
    linear = np.where(channels <= 0.04045, channels / 12.92, ((channels + 0.055) / 1.055) ** 2.4)
    return linear @ np.array([0.2126, 0.7152, 0.0722])


def contrast(first: np.ndarray, second: np.ndarray) -> np.ndarray:
    one, other = luminance(first), luminance(second)
    return (np.maximum(one, other) + 0.05) / (np.minimum(one, other) + 0.05)


def needed_strength(pixels: np.ndarray, veil: tuple[int, int, int], text: tuple[int, int, int]) -> np.ndarray:
    color = np.array(veil, dtype=float)
    ink = np.broadcast_to(np.array(text, dtype=float), pixels.shape)
    needed = np.ones(pixels.shape[:-1])
    for strength in np.linspace(1, 0, STRENGTH_STEPS):
        shown = color * strength + pixels * (1 - strength)
        needed = np.where(contrast(ink, shown) >= TEXT_CONTRAST, strength, needed)
    return needed


def cell_maximum(values: np.ndarray) -> np.ndarray:
    rows = -(-values.shape[0] // CELL_PX)
    columns = -(-values.shape[1] // CELL_PX)
    padded = np.pad(values, ((0, rows * CELL_PX - values.shape[0]), (0, columns * CELL_PX - values.shape[1])), mode="edge")
    return padded.reshape(rows, CELL_PX, columns, CELL_PX).max(axis=(1, 3))


def spread(cells: np.ndarray) -> np.ndarray:
    padded = np.pad(cells, REACH_CELLS, mode="edge")
    size = 2 * REACH_CELLS + 1
    shifted = [padded[row:row + cells.shape[0], column:column + cells.shape[1]] for row in range(size) for column in range(size)]
    return np.max(shifted, axis=0)


def daylight(source: Path, scene: Path, values: dict[str, str]) -> None:
    pixels = np.asarray(Image.open(source).convert("RGB"), dtype=float)
    canvas = np.array(token_color(values, "--color-canvas"))
    sky = np.median(pixels[400:500, 780:880], axis=(0, 1))
    distance = np.linalg.norm(pixels - sky, axis=2, keepdims=True)
    lift = np.exp(-(distance / 47) ** 2)
    colors = pixels + (canvas - sky) * lift
    Image.fromarray(np.clip(colors, 0, 255).astype(np.uint8)).save(scene, quality=82, method=6)


def extra_veil(scene: Path, values: dict[str, str]) -> np.ndarray:
    pixels = np.asarray(Image.open(scene).convert("RGB"))
    palette, indices = np.unique(pixels.reshape(-1, 3), axis=0, return_inverse=True)
    canvas = token_color(values, "--color-canvas")
    inks = [token_color(values, name) for name in WALL_INKS]
    weakest = min(inks, key=lambda ink: contrast(np.array(ink), np.array(canvas)))
    strengths = needed_strength(palette, canvas, weakest)
    needed = cell_maximum(strengths[indices].reshape(pixels.shape[:2]))
    top, foot = token_share(values, "--wall-veil-top"), token_share(values, "--wall-veil-foot")
    base = top + (foot - top) * ((np.arange(needed.shape[0])[:, None] + 0.5) / needed.shape[0])
    return spread(np.clip((needed - base) / (1 - base), 0, 1))


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> None:
    tokens = TOKENS.read_text(encoding="utf-8")
    record = {}
    for theme in ("night", "light"):
        values = token_values(tokens, theme)
        for name in SCENES:
            source = BACKGROUNDS / f"{name}.webp"
            scene = source
            if theme == "light":
                scene = BACKGROUNDS / f"{name}-light.webp"
                daylight(source, scene, values)
            alpha = np.round(extra_veil(scene, values) * 255).astype(np.uint8)
            veil = BACKGROUNDS / f"{scene.stem}-veil.png"
            Image.fromarray(np.stack([np.zeros_like(alpha), alpha], axis=-1)).save(veil, optimize=True)
            record[scene.name] = {
                "theme": theme,
                "scene_sha256": digest(scene),
                "veil": veil.name,
                "veil_sha256": digest(veil),
                "tokens": {name: resolved(values, name) for name in ("--color-canvas", *WALL_INKS, "--wall-veil-top", "--wall-veil-foot")},
            }
    RECORD.write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()

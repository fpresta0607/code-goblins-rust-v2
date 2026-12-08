export type Theme = "night" | "light";

export const THEME_STORAGE_KEY = "goblins-theme";

export function readTheme(storage: Pick<Storage, "getItem">): Theme {
  return storage.getItem(THEME_STORAGE_KEY) === "light" ? "light" : "night";
}

export function applyTheme(theme: Theme, root: Pick<Element, "setAttribute" | "removeAttribute">): void {
  if (theme === "light") root.setAttribute("data-theme", "light");
  else root.removeAttribute("data-theme");
}

export function persistTheme(theme: Theme, storage: Pick<Storage, "setItem">): void {
  storage.setItem(THEME_STORAGE_KEY, theme);
}

(platform, mark) => {
  window.goblinsDesktop = platform;
  const isMac = platform === "macos";
  const style = new CSSStyleSheet();
  style.replaceSync(`
    :root { --window-strip: var(--control-lg); scrollbar-width: thin; scrollbar-color: var(--color-muted) var(--color-sunk); }
    body { padding-top: var(--window-strip); }
    #root > .ui.h-dvh { height: calc(100dvh - var(--window-strip)); }
    .window-strip {
      position: fixed; inset: 0 0 auto; z-index: 100; box-sizing: border-box;
      height: var(--window-strip); display: flex; align-items: center;
      padding: 0 var(--space-1) 0 var(--space-4);
      background: var(--color-sunk); box-shadow: inset 0 -1px var(--color-divider);
      color: var(--color-muted); user-select: none; -webkit-user-select: none;
    }
    .window-strip.mac { padding-left: calc(2 * var(--control-lg)); }
    .window-strip > svg { width: var(--space-6); height: var(--space-6); }
    .window-strip strong {
      margin: 0 var(--space-2); font: var(--text-lg)/1 var(--font-display);
      background: var(--gradient-brand); background-clip: text; -webkit-background-clip: text; color: transparent;
    }
    .window-strip [role="status"] {
      min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
      margin: 0 var(--space-3); font: var(--text-xs)/1.5 var(--font-body);
    }
    .window-strip button {
      display: grid; place-items: center; flex: none; width: var(--control-lg); height: var(--control-md);
      border: 0; padding: 0; border-radius: var(--radius-control); background: none; color: inherit;
    }
    .window-strip button[aria-haspopup] { margin-right: auto; }
    .window-strip button:hover { background: var(--color-tint); color: var(--color-text); }
    .window-strip button:last-child:not([aria-haspopup]):hover { color: var(--color-danger); }
    .window-strip button:focus-visible { outline: 2px solid var(--color-focus); }
    .window-strip button svg { width: var(--icon-md); height: var(--icon-md); }
  `);
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, style];
  window.addEventListener("DOMContentLoaded", () => {
    const strip = document.createElement("div");
    strip.setAttribute("role", "banner");
    strip.setAttribute("aria-label", "Code Goblins");
    strip.className = isMac ? "window-strip mac" : "window-strip";
    strip.innerHTML = mark + "<strong>Code Goblins</strong>";
    const status = document.createElement("span");
    status.setAttribute("role", "status");
    window.addEventListener("goblins-notice", (event) => {
      status.textContent = status.title = event.detail;
    });
    const send = async (action) => {
      try {
        const isMaximized = await window.__TAURI_INTERNALS__.invoke("window_action", { action });
        if (status.textContent === "Window unavailable") status.textContent = "";
        if (!isMac && action === "state") {
          label(toggle, isMaximized ? "Restore" : "Maximize", isMaximized ? "M8 8h11v11H8zM5 15V5h10" : "M5 5h14v14H5z");
        }
      } catch {
        status.textContent = "Window unavailable";
      }
    };
    const label = (button, name, path) => {
      button.title = name;
      button.setAttribute("aria-label", name);
      button.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="${path}"/></svg>`;
    };
    const control = (action, name, path) => {
      const button = document.createElement("button");
      button.type = "button";
      label(button, name, path);
      button.onclick = () => send(action);
      strip.append(button);
      return button;
    };
    control("menu", "Workshop", "M4 7h16M4 12h16M4 17h16").setAttribute("aria-haspopup", "menu");
    strip.append(status);
    let toggle;
    if (!isMac) {
      control("minimize", "Minimize", "M5 12h14");
      toggle = control("toggle", "Maximize", "M5 5h14v14H5z");
      control("close", "Close window", "M6 6l12 12M18 6 6 18");
      window.addEventListener("resize", () => send("state"));
      send("state");
    }
    strip.onmousedown = (event) => {
      if (event.button !== 0 || event.target.closest("button")) return;
      event.preventDefault();
      send(event.detail === 2 ? "toggle" : "drag");
    };
    document.body.prepend(strip);
  }, { once: true });
}

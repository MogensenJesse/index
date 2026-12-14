import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import App from "./App";
import "./ui/tokens.css";
import "./ui/kit.css";
import "./styles.css";
import { initScrollbars } from "./scrollbars";
import { useApp, type Theme } from "./store";

// Dev builds only: lets test scripts drive the app over the WebView debugging port (window.app.getState().open(...)).
if (import.meta.env.DEV) Object.assign(window, { app: useApp });

initScrollbars();

// The theme lives on <html> (tokens.css), set before the first render so nothing flashes. The window's own background,
// which shows while it resizes, follows.
function applyTheme({ theme, greyAccent }: { theme: Theme; greyAccent: boolean }) {
  const root = document.documentElement;
  root.dataset.theme = theme;
  if (greyAccent) root.dataset.accent = "grey";
  else delete root.dataset.accent;
  const bg = getComputedStyle(root).getPropertyValue("--bg-0").trim();
  getCurrentWebviewWindow().setBackgroundColor(bg).catch(() => {}); // not in the plain-browser dev page
}
applyTheme(useApp.getState());
useApp.subscribe((s, prev) => void ((s.theme !== prev.theme || s.greyAccent !== prev.greyAccent) && applyTheme(s)));

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);

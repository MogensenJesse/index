import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./ui/tokens.css";
import "./ui/kit.css";
import "./styles.css";
import { initScrollbars } from "./scrollbars";
import { useApp } from "./store";

// Dev builds only: lets test scripts drive the app over the WebView debugging port (window.app.getState().open(...)).
if (import.meta.env.DEV) Object.assign(window, { app: useApp });

initScrollbars();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);

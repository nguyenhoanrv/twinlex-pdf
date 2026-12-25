import React from "react";
import ReactDOM from "react-dom/client";
import "./index.css";
import App from "./App";
import { applyStoredTheme } from "./components/theme-provider";
import { watchScrollbarKind } from "./shell/scrollbar-kind";

applyStoredTheme();
watchScrollbarKind();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);

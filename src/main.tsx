import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import PopoutApp from "./PopoutApp";

// A pop-out window carries its word in the query string
// (src-tauri/src/popout.rs), and so does the clipboard lookup window
// (src-tauri/src/lookup.rs); the main window has neither.
const params = new URLSearchParams(window.location.search);
const popoutWord = params.get("popout");
const lookupWord = params.get("lookup");

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {lookupWord !== null ? (
      <PopoutApp word={lookupWord} lookup />
    ) : popoutWord !== null ? (
      <PopoutApp word={popoutWord} />
    ) : (
      <App />
    )}
  </React.StrictMode>,
);

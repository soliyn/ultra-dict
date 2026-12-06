import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import LookupApp from "./LookupApp";
import PopupApp from "./PopupApp";

// The lookup window carries its first word in the query string
// (src-tauri/src/lookup.rs), the hover popup a bare `popup`
// (src-tauri/src/hover/popup.rs); the main window has neither.
const params = new URLSearchParams(window.location.search);
const lookupWord = params.get("lookup");

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {params.has("popup") ? <PopupApp /> : lookupWord !== null ? <LookupApp word={lookupWord} /> : <App />}
  </React.StrictMode>,
);

import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import LookupApp from "./LookupApp";
import PopupApp from "./PopupApp";

// The lookup window's page has a bare `lookup` in its query string
// (src-tauri/src/lookup.rs), the hover popup's a bare `popup`
// (src-tauri/src/hover/popup.rs); the main window's neither.
const params = new URLSearchParams(window.location.search);

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>{params.has("popup") ? <PopupApp /> : params.has("lookup") ? <LookupApp /> : <App />}</React.StrictMode>,
);

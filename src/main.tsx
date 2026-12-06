import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import LookupApp from "./LookupApp";

// The lookup window carries its first word in the query string
// (src-tauri/src/lookup.rs); the main window has none.
const lookupWord = new URLSearchParams(window.location.search).get("lookup");

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>{lookupWord !== null ? <LookupApp word={lookupWord} /> : <App />}</React.StrictMode>,
);

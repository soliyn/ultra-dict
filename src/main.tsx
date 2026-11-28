import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import PopoutApp from "./PopoutApp";

// A pop-out window carries its word in the query string
// (src-tauri/src/popout.rs); the main window has none.
const popoutWord = new URLSearchParams(window.location.search).get("popout");

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {popoutWord === null ? <App /> : <PopoutApp word={popoutWord} />}
  </React.StrictMode>,
);

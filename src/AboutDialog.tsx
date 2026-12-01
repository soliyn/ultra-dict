// Help > About: the app's name and version, and the legal notices the
// AGPL-3.0 asks of an interactive program (§5d: copyright, no warranty, the
// licence), with a link to this version's source (§6). "Licence" and
// "Third-party notices" open the texts in a dialog stacked on this one. Both
// are loaded only then: the notices run to hundreds of kilobytes.

import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Dialog } from "./Dialog";
import { strings } from "./strings";

/** The public repository; each release is tagged `v<version>` in it. */
const REPOSITORY = "https://github.com/soliyn/ultra-dict";

type Text = "licence" | "notices";

const load: Record<Text, () => Promise<string>> = {
  licence: () => import("../LICENSE?raw").then((m) => m.default),
  notices: () => import("./generated/third-party-notices.txt?raw").then((m) => m.default),
};

export function AboutDialog({ onClose }: { onClose(): void }) {
  const [version, setVersion] = useState<string | null>(null);
  const [text, setText] = useState<Text | null>(null);
  useEffect(() => {
    getVersion()
      .then(setVersion)
      .catch(() => {});
  }, []);

  return (
    <Dialog title={strings.appName} className="about-dialog" onClose={onClose}>
      <div className="about">
        <p>{version === null ? " " : strings.appVersion(version)}</p>
        <p>{strings.appDescription}</p>
        <p>{strings.aboutCopyright}</p>
        <p className="about-legal">{strings.aboutLicence}</p>
        <p className="about-legal">{strings.aboutWarranty}</p>
        <div className="about-links">
          <button
            className="button"
            disabled={version === null}
            onClick={() => version !== null && openUrl(`${REPOSITORY}/tree/v${version}`).catch(() => {})}
          >
            {strings.aboutSource}
          </button>
          <button className="button" onClick={() => setText("licence")}>
            {strings.aboutLicenceButton}
          </button>
          <button className="button" onClick={() => setText("notices")}>
            {strings.aboutNotices}
          </button>
        </div>
        <div className="about-actions">
          <button className="button" onClick={onClose} data-autofocus>
            {strings.close}
          </button>
        </div>
      </div>
      {text !== null && <TextDialog which={text} onClose={() => setText(null)} />}
    </Dialog>
  );
}

/** The licence or the third-party notices, as plain text. */
function TextDialog({ which, onClose }: { which: Text; onClose(): void }) {
  const [content, setContent] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    load[which]()
      .then((loaded) => current && setContent(loaded))
      .catch(() => current && setContent(strings.aboutTextUnavailable));
    return () => {
      current = false;
    };
  }, [which]);

  return (
    <Dialog
      title={which === "licence" ? strings.aboutLicenceTitle : strings.aboutNoticesTitle}
      className="about-text-dialog"
      resizable={{ minWidth: 360, minHeight: 240 }}
      onClose={onClose}
    >
      {/* Focusable, so the keyboard scrolls it. */}
      <pre className="about-text" tabIndex={0} data-autofocus>
        {content ?? " "}
      </pre>
    </Dialog>
  );
}

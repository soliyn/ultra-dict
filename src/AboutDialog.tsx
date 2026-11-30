// Help > About: the app's name and version.

import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { Dialog } from "./Dialog";
import { strings } from "./strings";

export function AboutDialog({ onClose }: { onClose(): void }) {
  const [version, setVersion] = useState<string | null>(null);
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
        <div className="about-actions">
          <button className="button" onClick={onClose} data-autofocus>
            {strings.close}
          </button>
        </div>
      </div>
    </Dialog>
  );
}

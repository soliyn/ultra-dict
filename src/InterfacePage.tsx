// Settings > Interface: the "System tray icon" section. "Start to system
// tray" and "Close to system tray" need the tray icon, so they are disabled
// (and saved off) while it is off. Changes apply at once: the icon appears
// or goes as its box is ticked.

import { useRef } from "react";
import type { InterfaceSettings } from "./api";
import { NoticeBox } from "./LibraryPages";
import { strings } from "./strings";
import type { AppSettingsState } from "./useAppSettings";

export function InterfacePage({ appSettings }: { appSettings: AppSettingsState }) {
  const { settings, notice, busy, update, dismissNotice } = appSettings;
  // The dependent boxes as they were before the tray was turned off, to put
  // back when it is turned on again.
  const beforeTrayOff = useRef<Pick<InterfaceSettings, "startToTray" | "closeToTray">>({
    startToTray: false,
    closeToTray: true,
  });

  if (settings === null) return <NoticeBox notice={notice} onDismiss={dismissNotice} />;
  const ui = settings.interface;
  const set = (change: Partial<InterfaceSettings>) => void update({ interface: { ...ui, ...change } });

  const setTrayIcon = (on: boolean) => {
    if (on) set({ trayIcon: true, ...beforeTrayOff.current });
    else {
      beforeTrayOff.current = { startToTray: ui.startToTray, closeToTray: ui.closeToTray };
      set({ trayIcon: false, startToTray: false, closeToTray: false });
    }
  };

  return (
    <section className="settings-form">
      <NoticeBox notice={notice} onDismiss={dismissNotice} />
      <fieldset className="settings-fieldset">
        <legend className="library-subtitle">{strings.trayIconSection}</legend>
        <label className="checkbox-label">
          <input
            type="checkbox"
            checked={ui.trayIcon}
            disabled={busy}
            onChange={(e) => setTrayIcon(e.target.checked)}
          />
          {strings.enableTrayIcon}
        </label>
        <label className="checkbox-label settings-dependent" title={strings.startToTrayHint}>
          <input
            type="checkbox"
            checked={ui.startToTray}
            disabled={busy || !ui.trayIcon}
            onChange={(e) => set({ startToTray: e.target.checked })}
          />
          {strings.startToTray}
        </label>
        <label className="checkbox-label settings-dependent" title={strings.closeToTrayHint}>
          <input
            type="checkbox"
            checked={ui.closeToTray}
            disabled={busy || !ui.trayIcon}
            onChange={(e) => set({ closeToTray: e.target.checked })}
          />
          {strings.closeToTray}
        </label>
      </fieldset>
    </section>
  );
}

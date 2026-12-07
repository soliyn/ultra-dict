// The app's settings (`settings.json`) as the Settings pages show and change
// them: the Interface and Hotkeys pages.

import { useCallback, useEffect, useState } from "react";
import * as api from "./api";
import type { Notice } from "./LibraryPages";
import { strings } from "./strings";

export type AppSettingsState = ReturnType<typeof useAppSettings>;

/** Loads the settings once; `update` saves and applies a change at once. */
export function useAppSettings() {
  const [settings, setSettings] = useState<api.AppSettings | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [busy, setBusy] = useState(false);

  // Loaded once, and again when the tray's "Look up clipboard text" or "Look
  // up word under pointer" changes them.
  useEffect(() => {
    let live = true;
    const load = () =>
      api.settings().then(
        (s) => live && setSettings(s),
        (e) => live && setNotice({ message: strings.loadSettingsFailed(String(e)), error: true }),
      );
    void load();
    const unlisten = api.onSettingsChanged(() => void load());
    return () => {
      live = false;
      void unlisten.then((stop) => stop());
    };
  }, []);

  const update = useCallback(async (change: Parameters<typeof api.updateSettings>[0]) => {
    setBusy(true);
    setNotice(null);
    try {
      setSettings(await api.updateSettings(change));
    } catch (e) {
      setNotice({ message: strings.settingFailed(String(e)), error: true });
      // A change can be saved but not applied: show what was saved.
      api.settings().then(setSettings, () => {});
    } finally {
      setBusy(false);
    }
  }, []);

  const dismissNotice = useCallback(() => setNotice(null), []);

  return { settings, notice, busy, update, dismissNotice };
}

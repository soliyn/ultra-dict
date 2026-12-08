// The app's settings (`settings.json`) as the Settings pages show and change
// them: the Interface and Hotkeys pages.

import { useCallback, useEffect, useRef, useState } from "react";
import * as api from "./api";
import type { Notice } from "./LibraryPages";
import { strings } from "./strings";

export type AppSettingsState = ReturnType<typeof useAppSettings>;

/** Loads the settings once; `update` saves and applies a change at once. */
export function useAppSettings() {
  const [settings, setSettings] = useState<api.AppSettings | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [busy, setBusy] = useState(false);

  // Bumped by each change made here, so a reload asked for before it can't
  // put older settings back.
  const changes = useRef(0);

  // Loaded once, and again whenever they change (`settings-changed`: the
  // tray's "Look up clipboard text" or "Look up word under pointer", or a
  // change made here).
  useEffect(() => {
    let live = true;
    const load = () => {
      const asked = changes.current;
      return api.settings().then(
        (s) => live && asked === changes.current && setSettings(s),
        (e) => live && setNotice({ message: strings.loadSettingsFailed(String(e)), error: true }),
      );
    };
    void load();
    const unlisten = api.onSettingsChanged(() => void load());
    return () => {
      live = false;
      void unlisten.then((stop) => stop());
    };
  }, []);

  const update = useCallback(async (change: Parameters<typeof api.updateSettings>[0]) => {
    changes.current += 1;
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

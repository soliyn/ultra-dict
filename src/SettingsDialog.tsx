// The Settings dialog (File > Settings…, Ctrl+,): the app's own settings.
// None yet; the dictionaries have their own dialog (DictionariesDialog.tsx).

import { Dialog } from "./Dialog";
import { strings } from "./strings";

export function SettingsDialog({ onClose }: { onClose(): void }) {
  return (
    <Dialog title={strings.settings} className="settings-dialog" onClose={onClose}>
      <p className="placeholder settings-empty">{strings.noSettings}</p>
    </Dialog>
  );
}

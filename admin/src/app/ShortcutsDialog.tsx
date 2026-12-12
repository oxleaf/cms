// The "Keyboard shortcuts" dialog: the shortcut map in the platform's form ("⌘K" or "Ctrl K").

import { t, type MessageKey } from "../i18n";
import { shortcutText, type KeyNames } from "../lib/shortcuts";
import { Dialog } from "../ui/Dialog";

/** One row of the map: the keys, or a fixed text such as "?", and what they do. */
const ROWS: readonly { keys: readonly string[] | string; action: MessageKey }[] = [
  { keys: ["mod", "k"], action: "shortcuts.palette" },
  { keys: "?", action: "shortcuts.help" },
  { keys: "escape", action: "shortcuts.close" },
  { keys: ["mod", "s"], action: "shortcuts.save" },
  { keys: ["mod", "enter"], action: "shortcuts.createSelect" },
  { keys: ["mod", "enter"], action: "shortcuts.newTab" },
  { keys: ["mod", "alt", "p"], action: "shortcuts.preview" },
  { keys: ["mod", "b"], action: "shortcuts.bold" },
  { keys: ["mod", "i"], action: "shortcuts.italic" },
];

export interface ShortcutsDialogProps {
  open: boolean;
  onClose: () => void;
  /** Where focus goes when the dialog closes. */
  finalFocus: () => HTMLElement | boolean | null;
}

/** The dialog; Escape closes it and returns focus to where it was opened from. */
export default function ShortcutsDialog({ open, onClose, finalFocus }: ShortcutsDialogProps) {
  const names: KeyNames = {
    ctrl: t("shortcuts.key.ctrl"),
    alt: t("shortcuts.key.alt"),
    enter: t("shortcuts.key.enter"),
  };
  const keysOf = (keys: readonly string[] | string): string => {
    if (keys === "escape") return t("shortcuts.key.escape");
    return typeof keys === "string" ? keys : shortcutText(keys, names);
  };
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={t("nav.shortcuts")}
      finalFocus={finalFocus}
      size="lg"
    >
      <table className="w-full text-base">
        <thead className="sr-only">
          <tr>
            <th scope="col">{t("shortcuts.col.keys")}</th>
            <th scope="col">{t("shortcuts.col.action")}</th>
          </tr>
        </thead>
        <tbody>
          {ROWS.map((row) => (
            <tr key={row.action} className="border-b border-border-default last:border-b-0">
              <td className="py-1.5 pr-4 whitespace-nowrap">
                <kbd className="rounded-sm border border-border-default bg-surface-sunken px-1.5 py-0.5 text-sm">
                  {keysOf(row.keys)}
                </kbd>
              </td>
              <td className="py-1.5 text-text">{t(row.action)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Dialog>
  );
}

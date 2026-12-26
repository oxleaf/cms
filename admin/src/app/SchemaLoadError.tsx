import { useRef, useState } from "react";
import { t } from "../i18n";
import { Button } from "../ui/Button";

/**
 * The load error in place of every signed-in screen while the schema description was never read
 * (`schema_describe` failed at boot). "Try again" runs `read`, which resolves with what shows the
 * admin, or with `null` when the read failed again: then the error stays.
 */
export function SchemaLoadError({ read }: { read: () => Promise<(() => void) | null> }) {
  const [busy, setBusy] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const retry = async () => {
    setBusy(true);
    const show = await read();
    setBusy(false);
    if (show === null) return;
    // The button goes away with the error: its focus moves to the content that takes its place.
    if (document.activeElement === button.current) document.getElementById("main")?.focus();
    show();
  };
  return (
    <div role="alert" className="flex max-w-xl flex-col items-start gap-3">
      <p className="text-base text-text">{t("error.load")}</p>
      {/* Not `busy`, which disables the button: a disabled button loses the keyboard focus. */}
      <Button
        ref={button}
        aria-busy={busy ? true : undefined}
        className="aria-busy:opacity-50"
        onClick={() => {
          if (!busy) void retry();
        }}
      >
        {t("common.tryAgain")}
      </Button>
    </div>
  );
}

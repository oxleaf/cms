import { useState } from "react";
import { useAdminRouter } from "../app/adminRouter";
import { t } from "../i18n";

/** The inline load error, with "Try again", which reloads the screen. */
export default function View() {
  const router = useAdminRouter();
  const [busy, setBusy] = useState(false);
  return (
    <div role="alert">
      <p>{t("error.load")}</p>
      <button
        type="button"
        disabled={busy}
        onClick={() => {
          setBusy(true);
          void router.reload().finally(() => {
            setBusy(false);
          });
        }}
      >
        {t("common.tryAgain")}
      </button>
    </div>
  );
}

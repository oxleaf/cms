import { useState } from "react";
import { useAdminRouter } from "../app/adminRouter";
import { t } from "../i18n";
import { Button } from "../ui/Button";

/** The inline load error, with "Try again", which reloads the screen. */
export default function View() {
  const router = useAdminRouter();
  const [busy, setBusy] = useState(false);
  return (
    <div role="alert" className="flex max-w-xl flex-col items-start gap-3">
      <p className="text-base text-text">{t("error.load")}</p>
      <Button
        busy={busy}
        onClick={() => {
          setBusy(true);
          void router.reload().finally(() => {
            setBusy(false);
          });
        }}
      >
        {t("common.tryAgain")}
      </Button>
    </div>
  );
}

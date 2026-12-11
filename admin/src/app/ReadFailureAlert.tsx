import { t } from "../i18n";
import { Button } from "../ui/Button";
import type { ReadFailure } from "./actions";

/**
 * The alert of an open dialog whose read failed (admin-architecture 11.1): the failure's text,
 * and "Try again" only when the failure is transient.
 */
export function ReadFailureAlert({
  failure,
  onRetry,
}: {
  failure: ReadFailure;
  onRetry: () => void;
}) {
  return (
    <div role="alert" className="flex items-center justify-between gap-2">
      <span className="text-sm text-danger">{failure.text}</span>
      {failure.retry ? (
        <Button variant="ghost" onClick={onRetry}>
          {t("common.tryAgain")}
        </Button>
      ) : null}
    </div>
  );
}

import { useEffect, useRef, useState, type ReactNode } from "react";
import { useAdminRouter } from "../app/adminRouter";
import { t } from "../i18n";
import { AlertDialog } from "../ui/AlertDialog";
import { Button } from "../ui/Button";

/**
 * The unsaved-changes guard of a dirty form: in-app navigation asks "Leave without saving?", and
 * leaving the document asks the browser's own question. Both are removed as soon as the form is
 * clean. Returns the guard's dialog, which the form renders.
 */
export function useUnsavedGuard(dirty: boolean, title: string, onDiscard?: () => void): ReactNode {
  const router = useAdminRouter();
  const [pending, setPending] = useState<((leave: boolean) => void) | null>(null);
  const stayRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    // A clean form leaves the router's guard alone: another form on the screen (a leaf form beside
    // a dialog's form) may hold it. The cleanup removes the guard this form set.
    if (!dirty) return undefined;
    router.setGuard(
      () =>
        new Promise<boolean>((resolve) => {
          setPending(() => resolve);
        }),
    );
    const onBeforeUnload = (event: BeforeUnloadEvent) => {
      event.preventDefault();
    };
    window.addEventListener("beforeunload", onBeforeUnload);
    return () => {
      router.setGuard(null);
      window.removeEventListener("beforeunload", onBeforeUnload);
    };
  }, [dirty, router]);

  const answer = (leave: boolean) => {
    if (leave) onDiscard?.();
    pending?.(leave);
    setPending(null);
  };

  return (
    <AlertDialog
      open={pending !== null}
      onOpenChange={(open) => {
        if (!open) answer(false);
      }}
      title={t("guard.title")}
      description={t("guard.text", { title })}
      initialFocus={stayRef}
    >
      <Button
        ref={stayRef}
        onClick={() => {
          answer(false);
        }}
      >
        {t("guard.stay")}
      </Button>
      <Button
        variant="danger"
        onClick={() => {
          answer(true);
        }}
      >
        {t("guard.discard")}
      </Button>
    </AlertDialog>
  );
}

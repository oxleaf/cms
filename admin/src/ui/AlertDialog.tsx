import { AlertDialog as Base } from "@base-ui/react/alert-dialog";
import type { ReactNode } from "react";

/** A dialog that asks to confirm or cancel; `children` holds the two buttons. */
export function AlertDialog({
  open,
  onOpenChange,
  title,
  description,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: string;
  children: ReactNode;
}) {
  return (
    <Base.Root
      open={open}
      onOpenChange={(next) => {
        onOpenChange(next);
      }}
    >
      <Base.Portal>
        <Base.Backdrop className="fixed inset-0 bg-overlay" />
        <Base.Popup className="fixed top-1/2 left-1/2 w-full max-w-md -translate-x-1/2 -translate-y-1/2 rounded-xl bg-surface-raised p-6 text-text shadow-modal">
          <Base.Title className="text-lg font-semibold">{title}</Base.Title>
          {description === undefined ? null : (
            <Base.Description className="mt-2 text-base text-muted">{description}</Base.Description>
          )}
          <div className="mt-6 flex justify-end gap-2">{children}</div>
        </Base.Popup>
      </Base.Portal>
    </Base.Root>
  );
}

/** A button that closes the alert dialog. */
export function AlertDialogClose({
  children,
  onClick,
}: {
  children: ReactNode;
  onClick?: () => void;
}) {
  return (
    <Base.Close
      onClick={onClick}
      className="inline-flex h-8 items-center rounded-md border border-border-strong bg-surface px-3 text-base text-text"
    >
      {children}
    </Base.Close>
  );
}

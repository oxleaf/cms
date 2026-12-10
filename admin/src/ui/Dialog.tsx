import { Dialog as Base } from "@base-ui/react/dialog";
import type { ReactNode } from "react";

/** A modal dialog with a title; `children` is its content and actions. */
export function Dialog({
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
          <div className="mt-4">{children}</div>
        </Base.Popup>
      </Base.Portal>
    </Base.Root>
  );
}

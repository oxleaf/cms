import type { ReactNode } from "react";

/** The buttons that end a dialog, below a rule that runs to the dialog's edges. */
export function DialogActions({ children }: { children: ReactNode }) {
  return (
    <div className="-mx-6 mt-2 -mb-6 flex flex-wrap items-center justify-end gap-2.5 border-t border-border-default px-6 pt-4 pb-[18px]">
      {children}
    </div>
  );
}

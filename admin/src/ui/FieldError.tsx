import { CircleAlert } from "lucide-react";
import type { ReactNode } from "react";
import { Icon } from "./Icon";

/** The problem of a field, below its control. `id` is what the control's `aria-describedby` names. */
export function FieldError({ id, children }: { id?: string; children: ReactNode }) {
  return (
    <p id={id} className="flex items-start gap-1.5 text-sm text-danger">
      <span className="mt-px shrink-0">
        <Icon icon={CircleAlert} name="circle-alert" />
      </span>
      {children}
    </p>
  );
}

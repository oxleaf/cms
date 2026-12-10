import { clsx } from "clsx";
import { Circle, CircleSlash, Clock, Contrast, type LucideIcon } from "lucide-react";
import { tEnum } from "../i18n";
import { Icon } from "./Icon";

export type Status = "draft" | "published" | "changed" | "scheduled" | "disabled";

/** Each status's colour utility and icon shape: colour is never the only signal. */
const PRESENTATION: Record<
  Status,
  { className: string; icon: LucideIcon; name: string; filled: boolean }
> = {
  draft: { className: "text-status-draft", icon: Circle, name: "circle", filled: false },
  published: {
    className: "text-status-published",
    icon: Circle,
    name: "circle-filled",
    filled: true,
  },
  changed: { className: "text-status-changed", icon: Contrast, name: "circle-half", filled: false },
  scheduled: { className: "text-status-scheduled", icon: Clock, name: "clock", filled: false },
  disabled: {
    className: "text-status-disabled",
    icon: CircleSlash,
    name: "circle-slash",
    filled: false,
  },
};

/** A leaf's status on a site: an icon of its own shape and the status's text. */
export function StatusBadge({ status }: { status: Status }) {
  const look = PRESENTATION[status];
  return (
    <span className={clsx("inline-flex items-center gap-1 text-xs font-medium", look.className)}>
      <Icon icon={look.icon} name={look.name} filled={look.filled} />
      {tEnum("status", status)}
    </span>
  );
}

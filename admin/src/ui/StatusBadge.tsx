import { clsx } from "clsx";
import { Circle, CircleSlash, Clock, Contrast, type LucideIcon } from "lucide-react";
import { tEnum } from "../i18n";
import { Icon } from "./Icon";
import { VisualText } from "./VisualText";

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

/**
 * A leaf's status on a site: an icon of its own shape and the status's text. With `textId` the
 * text is painted (`VisualText`) and kept in a visually hidden element of that id, for a widget
 * that names the status as its description rather than in its name.
 */
export function StatusBadge({ status, textId }: { status: Status; textId?: string }) {
  const look = PRESENTATION[status];
  const text = tEnum("status", status);
  return (
    <span
      className={clsx(
        "inline-flex h-[22px] w-fit shrink-0 items-center gap-[5px] rounded-sm border border-current px-[7px] text-xs font-medium whitespace-nowrap [&>svg]:size-3",
        look.className,
      )}
    >
      <Icon icon={look.icon} name={look.name} filled={look.filled} />
      {textId === undefined ? (
        text
      ) : (
        <>
          <span id={textId} className="sr-only">
            {text}
          </span>
          <VisualText text={text} />
        </>
      )}
    </span>
  );
}

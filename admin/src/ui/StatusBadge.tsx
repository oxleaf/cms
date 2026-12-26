import { clsx } from "clsx";
import { Circle, CircleSlash, Clock, Contrast, type LucideIcon } from "lucide-react";
import { t, tEnum } from "../i18n";
import { formatDateTime, formatDateTimeShort } from "../i18n/format";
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

/**
 * A leaf's status on a site: an icon of its own shape and the status's text. With `textId` the
 * text is an element of that id, for a widget described by the status (a tree item). In a list,
 * `scheduledFor` shows when a scheduled leaf goes live in place of the word, which assistive
 * technology and the tooltip keep, with the full date.
 */
export function StatusBadge({
  status,
  textId,
  scheduledFor = null,
}: {
  status: Status;
  textId?: string;
  scheduledFor?: string | null;
}) {
  const look = PRESENTATION[status];
  const text = tEnum("status", status);
  const date = status === "scheduled" ? scheduledFor : null;
  const full = date === null ? null : t("status.scheduledFor", { date: formatDateTime(date) });
  return (
    <span
      title={full ?? undefined}
      className={clsx(
        "inline-flex h-[22px] w-fit shrink-0 items-center gap-[5px] rounded-sm border border-current px-[7px] text-xs font-medium whitespace-nowrap [&>svg]:size-3 [&>svg]:stroke-2",
        look.className,
      )}
    >
      <Icon icon={look.icon} name={look.name} filled={look.filled} />
      {date !== null ? (
        <>
          <span className="sr-only">{full}</span>
          <span aria-hidden="true">{formatDateTimeShort(date)}</span>
        </>
      ) : textId === undefined ? (
        text
      ) : (
        <span id={textId}>{text}</span>
      )}
    </span>
  );
}

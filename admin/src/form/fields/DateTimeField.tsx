import { t } from "../../i18n";
import { useControlProps, useFieldValue, useInCell, useRenderProbe } from "../Field";
import type { FieldProps } from "../registry";
import { INPUT } from "./styles";

function pad(n: number): string {
  return String(n).padStart(2, "0");
}

/** A stored UTC time as the value of a `datetime-local` input in the browser's time zone. */
export function toLocalInput(stored: unknown): string {
  if (typeof stored !== "string") return "";
  const date = new Date(stored);
  if (Number.isNaN(date.getTime())) return "";
  return `${String(date.getFullYear()).padStart(4, "0")}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** The value of a `datetime-local` input, read in the browser's time zone, as the stored UTC time. */
export function fromLocalInput(input: string): string | null {
  if (input === "") return null;
  const date = new Date(input);
  if (Number.isNaN(date.getTime())) return input;
  return `${date.toISOString().slice(0, 19)}Z`;
}

/** The browser's time zone, for the help text. */
export function timeZone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone;
}

/**
 * Date/time: converts between the browser time zone and the stored UTC value; a date-only field
 * writes the stored date form.
 */
export function DateTimeField(props: FieldProps) {
  useRenderProbe(props.name, "DateTimeField");
  const { value, setValue } = useFieldValue(props);
  const control = useControlProps(props);
  const inCell = useInCell();
  const dateOnly = props.field.options["precision"] === "date";
  if (dateOnly) {
    return (
      <input
        {...control}
        type="date"
        value={typeof value === "string" ? value : ""}
        onChange={(event) => {
          setValue(event.target.value === "" ? null : event.target.value);
        }}
        className={`${INPUT} max-w-48`}
      />
    );
  }
  const zoneId = `${props.id}-zone`;
  // In a table the column header names the time zone, once for all rows.
  const describedBy =
    [control["aria-describedby"], inCell ? null : zoneId].filter(Boolean).join(" ") || undefined;
  return (
    <div className="flex flex-col gap-1">
      <input
        {...control}
        aria-describedby={describedBy}
        type="datetime-local"
        value={toLocalInput(value)}
        onChange={(event) => {
          setValue(fromLocalInput(event.target.value));
        }}
        className={`${INPUT} max-w-60`}
      />
      {inCell ? null : (
        <p id={zoneId} className="text-sm text-muted">
          {t("field.timeZone", { zone: timeZone() })}
        </p>
      )}
    </div>
  );
}

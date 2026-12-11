import { useId, useState, type KeyboardEvent, type MouseEvent } from "react";
import { t } from "../../i18n";
import { formatDimensions } from "../../i18n/format";
import { Button } from "../../ui/Button";
import type { FocalPoint } from "./model";

/** A named transform as the crop previews show it: its handle and declared size. */
export interface CropPreview {
  handle: string;
  width: number;
  height: number;
}

const clamp = (value: number) => Math.max(0, Math.min(100, Math.round(value)));

/**
 * The focal point editor: the image in a group "Focal point", where a click sets the point and the
 * marker "Move focal point" moves by 1 percentage point per arrow key (10 with Shift); the inputs
 * "Focal point X (%)" and "Focal point Y (%)"; "Reset focal point"; and one crop preview per named
 * transform, positioned by the point. When `src` fails to load, the image is `fallbackSrc`.
 */
export function FocalPointEditor({
  src,
  fallbackSrc,
  previewSrc,
  alt,
  value,
  onChange,
  disabled,
  previews,
}: {
  src: string;
  /** The image when `src` fails to load (an image the server refused or failed to make). */
  fallbackSrc?: string | null;
  previewSrc: string;
  alt: string;
  value: FocalPoint;
  onChange: (point: FocalPoint) => void;
  disabled: boolean;
  previews: readonly CropPreview[];
}) {
  const id = useId();
  // The `src` that failed to load; a new `src` is tried again.
  const [failed, setFailed] = useState<string | null>(null);
  const shown =
    failed === src && fallbackSrc !== null && fallbackSrc !== undefined ? fallbackSrc : src;
  const set = (x: number, y: number) => {
    onChange({ x: clamp(x), y: clamp(y) });
  };

  const onClick = (event: MouseEvent<HTMLImageElement>) => {
    if (disabled) return;
    const box = event.currentTarget.getBoundingClientRect();
    set(
      ((event.clientX - box.left) / box.width) * 100,
      ((event.clientY - box.top) / box.height) * 100,
    );
  };

  const onKey = (event: KeyboardEvent<HTMLButtonElement>) => {
    const step = event.shiftKey ? 10 : 1;
    const moves: Record<string, [number, number]> = {
      ArrowLeft: [-step, 0],
      ArrowRight: [step, 0],
      ArrowUp: [0, -step],
      ArrowDown: [0, step],
    };
    const move = moves[event.key];
    if (move === undefined || disabled) return;
    event.preventDefault();
    set(value.x + move[0], value.y + move[1]);
  };

  const number = (axis: "x" | "y", label: string) => (
    <div className="flex flex-col gap-1">
      <label htmlFor={`${id}-${axis}`} className="text-base font-medium text-text">
        {label}
      </label>
      <input
        id={`${id}-${axis}`}
        type="number"
        min={0}
        max={100}
        step={1}
        disabled={disabled}
        value={value[axis]}
        onChange={(event) => {
          const parsed = Number.parseInt(event.target.value, 10);
          if (Number.isNaN(parsed)) return;
          if (axis === "x") set(parsed, value.y);
          else set(value.x, parsed);
        }}
        className="h-8 w-24 rounded-md border border-border-strong bg-surface px-2.5 text-base text-text"
      />
    </div>
  );

  return (
    <div className="flex flex-col gap-4">
      <div role="group" aria-label={t("asset.focalPoint")} className="relative inline-block">
        <img
          src={shown}
          alt={alt}
          onClick={onClick}
          onError={() => {
            if (shown === src) setFailed(src);
          }}
          className="block max-h-96 max-w-full cursor-crosshair rounded-md"
        />
        <button
          type="button"
          aria-label={t("asset.moveFocal")}
          disabled={disabled}
          onKeyDown={onKey}
          className="absolute size-5 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-on-accent bg-accent shadow-overlay"
          style={{ left: `${String(value.x)}%`, top: `${String(value.y)}%` }}
        />
      </div>
      <div className="flex flex-wrap items-end gap-3">
        {number("x", t("asset.focalX"))}
        {number("y", t("asset.focalY"))}
        <Button
          disabled={disabled}
          onClick={() => {
            set(50, 50);
          }}
        >
          {t("asset.focalReset")}
        </Button>
      </div>
      {previews.length === 0 ? null : (
        <div className="flex flex-wrap gap-3">
          {previews.map((preview) => (
            <figure key={preview.handle} className="flex w-40 flex-col gap-1">
              <img
                src={previewSrc}
                alt=""
                className="w-full rounded-sm object-cover"
                style={{
                  aspectRatio: `${String(preview.width)} / ${String(preview.height)}`,
                  objectPosition: `${String(value.x)}% ${String(value.y)}%`,
                }}
              />
              <figcaption className="text-sm text-muted">
                {`${preview.handle} (${formatDimensions(preview.width, preview.height)})`}
              </figcaption>
            </figure>
          ))}
        </div>
      )}
    </div>
  );
}

import { clsx } from "clsx";
import {
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent,
  type RefObject,
} from "react";
import { t } from "../i18n";
import { Button } from "../ui/Button";
import { DocumentLink } from "../ui/Link";
import { RadioGroup } from "../ui/RadioGroup";
import type { PreviewController, PreviewState } from "./controller";
import { clampWidth, DEVICE_WIDTHS, DEVICES, PANE_WIDTH, type PreviewDevice } from "./pane";

/** The controller's state, re-rendering when it changes. */
export function usePreviewState(controller: PreviewController): PreviewState {
  return useSyncExternalStore(controller.subscribe, controller.getState);
}

/**
 * The separator between the form and the preview: dragging or the arrow keys resize the pane, Home
 * and End give it its widest and narrowest width. Its value is the pane's width in percent of
 * `container`.
 */
export function PreviewSplitter({
  width,
  container,
  onResize,
  className,
}: {
  width: number;
  container: RefObject<HTMLElement | null>;
  onResize: (width: number) => void;
  className?: string;
}) {
  const dragging = useRef(false);

  const fromPointer = (clientX: number) => {
    const box = container.current?.getBoundingClientRect();
    if (box === undefined || box.width <= 0) return;
    onResize(clampWidth(((box.right - clientX) / box.width) * 100));
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    let next: number | null = null;
    if (event.key === "ArrowLeft") next = width + PANE_WIDTH.step;
    else if (event.key === "ArrowRight") next = width - PANE_WIDTH.step;
    else if (event.key === "Home") next = PANE_WIDTH.max;
    else if (event.key === "End") next = PANE_WIDTH.min;
    if (next === null) return;
    event.preventDefault();
    onResize(clampWidth(next));
  };

  return (
    <div
      role="separator"
      tabIndex={0}
      aria-orientation="vertical"
      aria-label={t("preview.resize")}
      aria-valuenow={width}
      aria-valuemin={PANE_WIDTH.min}
      aria-valuemax={PANE_WIDTH.max}
      onKeyDown={onKeyDown}
      onPointerDown={(event: PointerEvent<HTMLDivElement>) => {
        dragging.current = true;
        event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={(event: PointerEvent<HTMLDivElement>) => {
        if (dragging.current) fromPointer(event.clientX);
      }}
      onPointerUp={(event: PointerEvent<HTMLDivElement>) => {
        if (!dragging.current) return;
        dragging.current = false;
        fromPointer(event.clientX);
        event.currentTarget.releasePointerCapture(event.pointerId);
      }}
      className={clsx(
        "w-2 flex-none cursor-col-resize touch-none self-stretch rounded-sm bg-border-default outline-none hover:bg-border-strong focus-visible:ring-2 focus-visible:ring-focus",
        className,
      )}
    />
  );
}

/** The size of an element, followed while it changes. */
function useSize(ref: RefObject<HTMLElement | null>): { width: number; height: number } {
  const [size, setSize] = useState({ width: 0, height: 0 });
  useEffect(() => {
    const element = ref.current;
    if (element === null) return undefined;
    const observer = new ResizeObserver(([entry]) => {
      if (entry !== undefined) {
        setSize({ width: entry.contentRect.width, height: entry.contentRect.height });
      }
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, [ref]);
  return size;
}

/**
 * The preview pane: a region "Preview" with its toolbar (device, refresh, the live page, close) and
 * the frame, scaled down when a device is wider than the pane.
 */
export function PreviewPane({
  controller,
  title,
  device,
  liveUrl,
  onDevice,
  onClose,
  frameRef,
  className,
  style,
}: {
  controller: PreviewController;
  title: string;
  device: PreviewDevice;
  /** The leaf's live page, when it is published. */
  liveUrl: string | null;
  onDevice: (device: PreviewDevice) => void;
  onClose: () => void;
  /** Receives the frame element, so "Skip to preview" can focus it. */
  frameRef?: RefObject<HTMLIFrameElement | null>;
  className?: string;
  style?: CSSProperties;
}) {
  const { phase } = usePreviewState(controller);
  const stageRef = useRef<HTMLDivElement>(null);
  const stage = useSize(stageRef);
  const deviceWidth = DEVICE_WIDTHS[device];
  const scale =
    deviceWidth === null || stage.width <= 0 ? 1 : Math.min(1, stage.width / deviceWidth);
  const scaled = scale < 1;

  const attach = (element: HTMLIFrameElement | null) => {
    if (frameRef !== undefined) frameRef.current = element;
    controller.attach(element);
  };

  return (
    <section
      aria-label={t("leaf.preview")}
      className={clsx(
        "flex min-h-96 flex-col overflow-hidden rounded-lg border border-border-default bg-surface",
        className,
      )}
      style={style}
    >
      <div className="flex flex-wrap items-end gap-3 border-b border-border-default p-3">
        <RadioGroup
          label={t("preview.device")}
          value={device}
          options={DEVICES.map((value) => ({ value, label: t(`preview.device.${value}`) }))}
          onValueChange={onDevice}
        />
        <span className="flex-1" />
        {scaled ? (
          <span className="text-base text-muted">
            {t("preview.scaled", { n: Math.round(scale * 100) })}
          </span>
        ) : null}
        <Button
          onClick={() => {
            controller.load();
          }}
        >
          {t("preview.refresh")}
        </Button>
        {liveUrl === null ? null : (
          <DocumentLink href={liveUrl} target="_blank" rel="noreferrer" className="text-base">
            {t("leaf.viewLive")}
          </DocumentLink>
        )}
        <Button onClick={onClose}>{t("preview.close")}</Button>
      </div>
      <div ref={stageRef} className="relative min-h-0 flex-1 overflow-hidden bg-surface-sunken">
        <div
          data-testid="preview-scale"
          className={clsx(deviceWidth !== null && !scaled && "mx-auto")}
          style={
            deviceWidth === null
              ? { width: "100%", height: "100%" }
              : {
                  width: deviceWidth,
                  height: scaled ? stage.height / scale : "100%",
                  transform: scaled ? `scale(${String(scale)})` : undefined,
                  transformOrigin: "top left",
                }
          }
        >
          <iframe
            ref={attach}
            title={t("preview.frame", { title })}
            referrerPolicy="no-referrer"
            // The page needs its scripts (client merge) and its own origin, which both ends of the
            // preview messages check. On another origin the sandbox also keeps it from navigating
            // the admin or opening dialogs over it; on the admin's own origin the page can reach
            // the admin's document, so the sandbox isolates nothing there (admin-architecture 8.2).
            // oxlint-disable-next-line react/iframe-missing-sandbox
            sandbox="allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox"
            className="block h-full w-full border-0"
          />
        </div>
        {phase === "unavailable" ? (
          <div className="absolute inset-0 flex flex-col items-center justify-center gap-3 bg-surface p-6 text-center">
            <p className="text-base text-text">{t("preview.unavailable")}</p>
            <Button
              onClick={() => {
                controller.load();
              }}
            >
              {t("common.tryAgain")}
            </Button>
          </div>
        ) : null}
      </div>
    </section>
  );
}

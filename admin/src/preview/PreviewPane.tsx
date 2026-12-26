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
import {
  CloudOff,
  ExternalLink,
  Maximize,
  Monitor,
  RefreshCw,
  Smartphone,
  Tablet,
  X,
  type LucideIcon,
} from "lucide-react";
import { useModalLayer } from "../app/modalLayer";
import { t } from "../i18n";
import { RAIL, useMediaQuery } from "../lib/media";
import { Button, buttonClass, IconButton } from "../ui/Button";
import { Icon } from "../ui/Icon";
import { DocumentLink } from "../ui/Link";
import { RadioGroup } from "../ui/RadioGroup";
import type { PreviewController, PreviewState } from "./controller";
import { clampWidth, DEVICE_WIDTHS, DEVICES, PANE_WIDTH, type PreviewDevice } from "./pane";

const DEVICE_ICONS: Record<PreviewDevice, LucideIcon> = {
  full: Maximize,
  desktop: Monitor,
  tablet: Tablet,
  mobile: Smartphone,
};

/** The size of a button in the pane's toolbar: a touch target on a phone. */
const TOOL = "text-body no-underline! md:size-8";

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
        "group z-1 -mx-1.25 flex w-2.5 flex-none cursor-col-resize touch-none items-center justify-center outline-none",
        // The rule between the form and the preview, with the grip in its middle.
        "relative before:absolute before:inset-y-0 before:left-1/2 before:w-px before:-translate-x-1/2 before:bg-border-default hover:before:bg-border-strong",
        className,
      )}
    >
      <span className="relative flex h-12 w-2.5 items-center justify-center rounded-sm border border-border-raised bg-surface group-hover:border-border-strong group-focus-visible:outline-2 group-focus-visible:outline-offset-1 group-focus-visible:outline-focus">
        <span className="h-6.25 w-0.75 bg-border-strong" />
      </span>
    </div>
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
 * the frame, scaled down when a device is wider than the pane. On a phone it is a dialog that
 * covers the screen, the editor waiting under it as it was.
 */
export function PreviewPane({
  controller,
  title,
  device,
  liveUrl,
  onDevice,
  onClose,
  fallbackFocus,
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
  /** On a phone: gets the focus back when the control that opened the pane is gone. */
  fallbackFocus?: () => HTMLElement | null;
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

  const cover = !useMediaQuery(RAIL);
  const paneRef = useRef<HTMLElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  useModalLayer(paneRef, cover, { onClose, initialFocus: closeRef, fallbackFocus });

  const devices = (
    <>
      <RadioGroup
        variant="segmented"
        label={t("preview.device")}
        value={device}
        options={DEVICES.map((value) => ({
          value,
          label: t(`preview.device.${value}`),
          icon: DEVICE_ICONS[value],
        }))}
        onValueChange={onDevice}
      />
      <span className="flex min-w-0 flex-1 flex-wrap gap-x-2.5 text-sm font-medium text-muted">
        <span className={clsx(scaled && "max-md:hidden")}>
          {deviceWidth === null
            ? t("preview.fullWidth")
            : t("preview.pixels", { n: String(deviceWidth) })}
        </span>
        {scaled ? <span>{t("preview.scaled", { n: Math.round(scale * 100) })}</span> : null}
      </span>
    </>
  );
  const refresh = (
    <IconButton
      label={t("preview.refresh")}
      title={t("preview.refresh")}
      className={TOOL}
      onClick={() => {
        controller.load();
      }}
    >
      <Icon icon={RefreshCw} name="refresh-cw" />
    </IconButton>
  );
  const leave = (
    <>
      {liveUrl === null ? null : (
        <DocumentLink
          href={liveUrl}
          target="_blank"
          rel="noreferrer"
          title={t("leaf.viewLive")}
          className={buttonClass("ghost", clsx("w-control px-0!", TOOL))}
        >
          <Icon icon={ExternalLink} name="external-link" />
          <span className="sr-only">{t("leaf.viewLive")}</span>
        </DocumentLink>
      )}
      <span aria-hidden="true" className="mx-1 h-4 w-px bg-border-default max-md:hidden" />
      <IconButton
        ref={closeRef}
        label={t("preview.close")}
        title={t("preview.close")}
        className={TOOL}
        onClick={onClose}
      >
        <Icon icon={X} name="x" />
      </IconButton>
    </>
  );

  return (
    <section
      ref={paneRef}
      {...(cover ? { role: "dialog", "aria-modal": true } : {})}
      aria-label={t("leaf.preview")}
      className={clsx("flex min-h-96 flex-col overflow-hidden bg-nav", className)}
      style={style}
    >
      {cover ? (
        <>
          <div className="flex h-16.25 shrink-0 items-center border-b border-border-default bg-surface pr-2.5 pl-gutter">
            <span aria-hidden="true" className="flex min-w-0 flex-1 flex-col">
              <span className="text-md font-semibold">{t("leaf.preview")}</span>
              <span className="truncate text-xs text-muted">{title}</span>
            </span>
            {leave}
          </div>
          <div className="flex shrink-0 items-center gap-3.5 px-3.5 py-2.25">
            {devices}
            {refresh}
          </div>
        </>
      ) : (
        <div className="flex h-13.75 shrink-0 items-center gap-2.5 border-b border-border-default bg-surface pr-3 pl-4">
          {devices}
          <span className="flex shrink-0 items-center gap-1">
            {refresh}
            {leave}
          </span>
        </div>
      )}
      <div
        className={clsx(
          "relative flex min-h-0 flex-1 flex-col p-5 max-md:px-0",
          cover && deviceWidth === null ? "pt-0 pb-0" : "max-md:py-3",
        )}
      >
        <div ref={stageRef} className="min-h-0 flex-1">
          <div
            data-testid="preview-scale"
            className={clsx(
              "bg-surface md:shadow-[0_0_0_1px_var(--color-border-raised)]",
              deviceWidth !== null && !scaled && "mx-auto",
            )}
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
        </div>
        {phase === "unavailable" ? (
          <div className="absolute inset-0 flex flex-col items-center justify-center gap-4 bg-surface p-6 text-center">
            <span className="text-muted [&>svg]:size-8">
              <Icon icon={CloudOff} name="cloud-off" />
            </span>
            <p className="text-lg font-semibold text-text">{t("preview.unavailable")}</p>
            <Button
              variant="primary"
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

// The video editor of an embed field and of rich text's "Video" dialog: the link, the title, the
// caption and the image. The link says which video it is, without the network; its details are
// asked for once a link names a new video, and again on "Refresh details". They fill in what the
// editor left open and never block a save.

import { useEffect, useRef, useState } from "react";
import { hasCapability } from "../../app/access";
import { AssetThumb } from "../../app/AssetThumb";
import { useData } from "../../data/context";
import { AdminError } from "../../data/errors";
import { useSession } from "../../data/session";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { AssetPicker } from "../asset/AssetPicker";
import {
  clockTime,
  embedLink,
  embedOf,
  MAX_CAPTION,
  MAX_TITLE,
  newEmbed,
  PROVIDER_NAMES,
  typedVideo,
  withMetadata,
  type Embed,
  type Provider,
} from "../embed";
import { useFormContext } from "../Field";
import { INPUT } from "../fields/styles";
import { useFormState } from "../model";
import { assetSummaryOf } from "../refs";
import { trimBlank } from "../validation/rules";

/** How long a link stays as it is before its details are asked for. */
const RESOLVE_DEBOUNCE_MS = 400;

export interface EmbedEditorProps {
  /** The id of the link's input; the ids of the other inputs derive from it. */
  id: string;
  value: unknown;
  /**
   * Changes the value. `change` gets the value of that moment, because the details of a video
   * arrive later than the change that asked for them.
   */
  update: (change: (current: unknown) => unknown) => void;
  disabled?: boolean;
  onBlur?: () => void;
  /** Wiring of the input that the value's problems are about. */
  describedBy?: string | undefined;
  invalid?: boolean;
  /** Whether the details of a video are being asked for. */
  onLoading?: (loading: boolean) => void;
}

type Request = { phase: "idle" } | { phase: "loading" } | { phase: "failed"; message: string };

/** The link input's text for a value: a link that names no video as it was typed. */
function linkOf(value: unknown): string {
  const embed = embedOf(value);
  if (embed !== null) return embedLink(embed);
  const url =
    typeof value === "object" && value !== null ? (value as { url?: unknown }).url : undefined;
  return typeof url === "string" ? url : "";
}

/** Whether `text` still is the link of `value`: a value from outside replaces what was typed. */
function isLinkOf(text: string, value: unknown): boolean {
  const video = typedVideo(text);
  if (video === null) return embedOf(value) === null && linkOf(value) === trimBlank(text);
  const embed = embedOf(value);
  return embed !== null && embed.url === video.url && embed.start === video.start;
}

function failureText(error: unknown, provider: Provider): string {
  const name = PROVIDER_NAMES[provider];
  if (error instanceof AdminError) {
    if (error.kind === "rate_limited") return t("error.kind.rateLimited");
    switch (error.payload["reason"]) {
      case "private_video":
        return t("embed.private", { provider: name });
      case "missing_unlisted_hash":
        return t("embed.unlisted");
      case "video_unavailable":
        return t("embed.notFound", { provider: name });
    }
  }
  return t("embed.failed");
}

export function EmbedEditor({
  id,
  value,
  update,
  disabled = false,
  onBlur,
  describedBy,
  invalid = false,
  onLoading,
}: EmbedEditorProps) {
  const data = useData();
  const session = useSession();
  const { form } = useFormContext();
  // The summary of the image can arrive after the image.
  useFormState(form, (state) => state.refsVersion);
  const embed = embedOf(value);
  const provider = embed === null ? null : PROVIDER_NAMES[embed.provider as Provider];
  const [typed, setTyped] = useState<string | null>(null);
  const [request, setRequest] = useState<Request>({ phase: "idle" });
  const [picking, setPicking] = useState(false);
  const imageButton = useRef<HTMLButtonElement>(null);
  // The videos this editor held, so that a link changed back brings its title and image back.
  const held = useRef(new Map<string, Embed>());
  // Only the answer to the last question counts.
  const question = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(
    () => () => {
      clearTimeout(timer.current);
    },
    [],
  );

  const show = (next: Request) => {
    setRequest(next);
    onLoading?.(next.phase === "loading");
  };

  /** Shows an image that the form has no summary of yet. */
  const learn = async (asset: string) => {
    if (form.refs.assets.has(asset)) return;
    try {
      const input = { site: form.site, leaves: [], assets: [asset] };
      form.addRefs(await data.read("ref_summaries", input));
    } catch {
      // The image shows without its thumbnail until the next load.
    }
  };

  const ask = async (video: Embed, resetPoster = false) => {
    clearTimeout(timer.current);
    const mine = (question.current += 1);
    show({ phase: "loading" });
    let found: Embed;
    try {
      found = await data.read("embed_resolve", { url: video.url });
    } catch (error) {
      if (mine === question.current) {
        show({ phase: "failed", message: failureText(error, video.provider as Provider) });
      }
      return;
    }
    if (mine !== question.current) return;
    show({ phase: "idle" });
    update((current) => withMetadata(current, found, resetPoster));
    if (found.poster !== null) void learn(found.poster.asset);
  };

  const type = (text: string) => {
    setTyped(text);
    if (embed !== null) held.current.set(embed.url, embed);
    const video = typedVideo(text);
    if (video === null) {
      const url = trimBlank(text);
      update(() => (url === "" ? null : { url }));
    } else {
      const known = held.current.get(video.url);
      const next = { ...(known ?? newEmbed(video)), start: video.start };
      update(() => next);
      if (embed?.url === video.url) return;
      if (next.fetched_at === null) {
        question.current += 1;
        clearTimeout(timer.current);
        show({ phase: "loading" });
        timer.current = setTimeout(() => void ask(next), RESOLVE_DEBOUNCE_MS);
        return;
      }
    }
    // Another link: an answer about the former one no longer matters.
    question.current += 1;
    clearTimeout(timer.current);
    show({ phase: "idle" });
  };

  const change = (patch: Partial<Embed>) => {
    update((current) => {
      const now = embedOf(current);
      return now === null ? current : { ...now, ...patch };
    });
  };

  // A problem is about the link until it names a video, and about the title after that.
  const problem = { "aria-describedby": describedBy, "aria-invalid": invalid ? true : undefined };
  const leave = () => {
    onBlur?.();
  };
  const link = typed !== null && isLinkOf(typed, value) ? typed : linkOf(value);
  const facts =
    embed === null
      ? []
      : [
          provider,
          embed.duration === null ? null : clockTime(embed.duration),
          embed.start === null || embed.start === 0
            ? null
            : t("embed.startsAt", { time: clockTime(embed.start) }),
        ].filter((fact) => fact !== null);
  const notice =
    request.phase === "loading"
      ? t("embed.loading")
      : request.phase === "failed"
        ? request.message
        : embed?.status === "unavailable"
          ? t("embed.unavailable", { provider: provider ?? "" })
          : null;

  const poster = embed?.poster ?? null;
  const image = poster === null ? undefined : form.refs.assets.get(poster.asset);
  const imageText =
    poster === null
      ? embed?.status === "ok" && hasCapability(session, "assets.upload")
        ? t("embed.imageLater", { provider: provider ?? "" })
        : t("embed.imageNone")
      : image === null
        ? t("relation.missing")
        : poster.source === "provider"
          ? t("embed.imageFrom", { provider: provider ?? "" })
          : (image?.filename ?? poster.asset);

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-col gap-1">
        <label htmlFor={id} className="text-base font-medium text-text">
          {t("embed.link")}
        </label>
        <input
          id={id}
          type="text"
          inputMode="url"
          spellCheck={false}
          value={link}
          disabled={disabled}
          onChange={(event) => {
            type(event.target.value);
          }}
          onBlur={leave}
          className={INPUT}
          {...(embed === null ? problem : {})}
        />
        {embed === null ? <p className="text-sm text-muted">{t("embed.linkHelp")}</p> : null}
        {embed === null ? null : (
          <div className="flex min-h-8 flex-wrap items-center justify-between gap-x-2">
            <p className="text-sm text-muted">{facts.join(" · ")}</p>
            {disabled ? null : (
              <Button
                variant="ghost"
                busy={request.phase === "loading"}
                onClick={() => void ask(embed)}
              >
                {t("embed.refresh")}
              </Button>
            )}
          </div>
        )}
        <p
          role="status"
          className={request.phase === "loading" ? "text-sm text-muted" : "text-sm text-warning"}
        >
          {notice}
        </p>
      </div>
      {embed === null ? null : (
        <>
          <div className="flex flex-col gap-1">
            <label htmlFor={`${id}-title`} className="text-base font-medium text-text">
              {t("embed.title")}
              <span aria-hidden="true" className="ml-0.5 text-danger">
                *
              </span>
            </label>
            <input
              id={`${id}-title`}
              type="text"
              aria-required="true"
              maxLength={MAX_TITLE}
              value={embed.title}
              disabled={disabled}
              onChange={(event) => {
                change({ title: event.target.value });
              }}
              onBlur={leave}
              className={INPUT}
              {...problem}
            />
          </div>
          <div className="flex flex-col gap-1">
            <label htmlFor={`${id}-caption`} className="text-base font-medium text-text">
              {t("embed.caption")}
            </label>
            <input
              id={`${id}-caption`}
              type="text"
              maxLength={MAX_CAPTION}
              value={embed.caption ?? ""}
              disabled={disabled}
              onChange={(event) => {
                change({ caption: event.target.value === "" ? null : event.target.value });
              }}
              onBlur={leave}
              className={INPUT}
            />
          </div>
          <div role="group" aria-labelledby={`${id}-image`} className="flex flex-col gap-1">
            <span id={`${id}-image`} className="text-base font-medium text-text">
              {t("embed.image")}
            </span>
            <div className="flex flex-wrap items-center gap-3 rounded-md border border-border-default px-3 py-2">
              <AssetThumb
                url={image?.thumbnail_url}
                kind="video"
                alt=""
                className="h-9 w-16 shrink-0 rounded-sm"
              />
              <span className="min-w-0 flex-1 text-sm text-muted">{imageText}</span>
              {disabled ? null : (
                <span className="flex flex-wrap items-center gap-1">
                  <Button
                    ref={imageButton}
                    variant="ghost"
                    onClick={() => {
                      setPicking(true);
                    }}
                    onBlur={leave}
                  >
                    {poster?.source === "custom" ? t("asset.replace") : t("embed.imageChoose")}
                  </Button>
                  {poster?.source === "custom" ? (
                    <Button
                      variant="ghost"
                      busy={request.phase === "loading"}
                      onClick={() => void ask(embed, true)}
                    >
                      {t("embed.imageReset", { provider: provider ?? "" })}
                    </Button>
                  ) : null}
                </span>
              )}
            </div>
          </div>
        </>
      )}
      <AssetPicker
        open={picking}
        onClose={() => {
          setPicking(false);
        }}
        title={t("embed.imageChoose")}
        site={form.site}
        accept={["image"]}
        multiple={false}
        capacity={null}
        onPick={([asset]) => {
          if (asset === undefined) return;
          form.addRefs({ assets: { [asset.id]: assetSummaryOf(asset, form.site) } });
          change({ poster: { asset: asset.id, source: "custom" } });
        }}
        finalFocus={() => imageButton.current}
      />
    </div>
  );
}

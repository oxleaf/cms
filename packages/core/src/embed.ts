import { imageMarkup, type ImageMarkup, type ImageOptions } from "./image.js";
import { isObject, string } from "./json.js";
import type { EmbedValue } from "./types.js";

/**
 * Whether the visitor may load the provider's player, asked when they press play. Only `true`
 * loads it.
 */
export type EmbedConsent = (embed: EmbedValue) => boolean | Promise<boolean>;

type Style = Readonly<Record<string, string>>;

/** What a video player renders. */
export interface EmbedMarkup {
  provider: EmbedValue["provider"];
  /** The accessible name of the play button and of the frame. */
  title: string;
  /** The poster, with an empty `alt`: the title names the button around it. */
  poster: ImageMarkup | null;
  /** The provider's player, to render only after the visitor pressed play. */
  iframe: {
    src: string;
    title: string;
    allow: string;
    referrerpolicy: "strict-origin-when-cross-origin";
  };
  /** The inline styles, by element; `iframe` is the frame and `label` the visible title. */
  styles: {
    wrapper: Style;
    button: Style;
    poster: Style;
    icon: Style;
    label: Style;
    iframe: Style;
  };
}

const NAMES = { youtube: "YouTube", vimeo: "Vimeo" } as const;
const ORIGINS = {
  youtube: "https://www.youtube-nocookie.com",
  vimeo: "https://player.vimeo.com",
} as const;
const FEATURES = ["autoplay", "encrypted-media", "fullscreen", "picture-in-picture"];
const MAX_START = 86_400;

const FILL = { position: "absolute", inset: "0", width: "100%", height: "100%" } as const;
const STYLES = {
  button: {
    ...FILL,
    padding: "0",
    border: "0",
    overflow: "hidden",
    background: "#000",
    color: "#fff",
    font: "inherit",
    cursor: "pointer",
    outlineOffset: "-4px",
  },
  poster: { ...FILL, objectFit: "cover" },
  // Centered on its own: the poster can stand in a `picture`, which takes part in the layout.
  icon: { position: "absolute", inset: "0", margin: "auto" },
  label: {
    position: "absolute",
    inset: "0 0 auto",
    padding: ".5rem 1rem",
    background: "rgba(0,0,0,.75)",
    textAlign: "start",
  },
  iframe: { ...FILL, border: "0" },
} as const;

/** The URL of the provider's player, or undefined when the members name no video. */
function playerUrl(embed: Record<string, unknown>): string | undefined {
  const id = string(embed["id"]) ?? "";
  const given = embed["start"];
  const start =
    typeof given === "number" && Number.isInteger(given) && given >= 1 && given <= MAX_START
      ? given
      : undefined;
  if (embed["provider"] === "youtube") {
    if (!/^[\w-]{11}$/.test(id)) return undefined;
    const from = start === undefined ? "" : `&start=${start}`;
    return `${ORIGINS.youtube}/embed/${id}?autoplay=1${from}`;
  }
  if (embed["provider"] === "vimeo") {
    const hash = string(embed["hash"]) ?? "";
    if (!/^[0-9]{1,12}$/.test(id) || !/^([0-9a-f]{6,32})?$/i.test(hash)) return undefined;
    const unlisted = hash === "" ? "" : `h=${hash.toLowerCase()}&`;
    const from = start === undefined ? "" : `#t=${start}s`;
    return `${ORIGINS.vimeo}/video/${id}?${unlisted}autoplay=1&dnt=1${from}`;
  }
  return undefined;
}

/**
 * The markup of a video player, or null for no embed or one that names no video. The members are
 * checked again, so a value that no save has checked cannot point the frame elsewhere. `options`
 * are the poster's.
 */
export function embedMarkup(
  embed: EmbedValue | null | undefined,
  options: ImageOptions = {},
): EmbedMarkup | null {
  if (!isObject(embed)) return null;
  const src = playerUrl(embed);
  if (src === undefined) return null;
  const provider = embed["provider"] as EmbedValue["provider"];
  // Only a draft can be without a title.
  const title = string(embed["title"])?.trim() || NAMES[provider];
  const ratio = string(embed["aspect_ratio"]) ?? "";
  const aspectRatio = /^[1-9][0-9]{0,4}\/[1-9][0-9]{0,4}$/.test(ratio) ? ratio : "16/9";
  const poster = imageMarkup(embed["poster"] as EmbedValue["poster"], options);
  return {
    provider,
    title,
    poster: poster === null ? null : { ...poster, img: { ...poster.img, alt: "" } },
    iframe: {
      src,
      title,
      // By name, because a frame that starts with a document of the page needs it (minijinja).
      allow: FEATURES.map((feature) => `${feature} ${ORIGINS[provider]}`).join("; "),
      // YouTube's player refuses to play without a referrer, also on a page that sends none.
      referrerpolicy: "strict-origin-when-cross-origin",
    },
    styles: { ...STYLES, wrapper: { position: "relative", aspectRatio } },
  };
}

// The value of an embed field and of an `embed` node in rich text, as the form holds it: the
// stored form of the server with every member. The video comes from its link alone, in the browser,
// so a video can be saved while its provider cannot be reached.

import type { ReadEmbedResolveOutput } from "../data/contract.gen";
import { trimBlank } from "./validation/rules";

export type Embed = ReadEmbedResolveOutput.Root;
export type Provider = "youtube" | "vimeo";

export const PROVIDER_NAMES: Readonly<Record<Provider, string>> = {
  youtube: "YouTube",
  vimeo: "Vimeo",
};

/** The most seconds a start time may have: one day. */
export const MAX_START = 86_400;
export const MAX_TITLE = 200;
export const MAX_CAPTION = 500;

/** The video a link names. */
export interface Video {
  provider: Provider;
  id: string;
  /** Vimeo's hash of an unlisted video. */
  hash: string | null;
  start: number | null;
  /** The canonical URL, which the server stores. */
  url: string;
}

/** Seconds from `90`, `90s`, `1m30s` or `1h2m3s`. */
function seconds(text: string | null | undefined): number | null {
  if (text === null || text === undefined) return null;
  const match = /^(?:(\d+)|(?=\d)(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s)?)$/.exec(text);
  if (match === null) return null;
  // A group that is not there is `undefined`, which reads as 0.
  const part = (index: number) => Number(match[index] || 0);
  const total = part(1) + part(2) * 3600 + part(3) * 60 + part(4);
  return total <= MAX_START ? total : null;
}

function youtube(url: URL, path: readonly string[], short: boolean): Video | null {
  const [first, second] = path;
  let id: string | null | undefined;
  if (short) id = first;
  else if (first === "watch" && path.length === 1) id = url.searchParams.get("v");
  else if (["embed", "shorts", "live", "v"].includes(first ?? "")) id = second;
  if (typeof id !== "string" || !/^[\w-]{11}$/.test(id)) return null;
  const start = seconds(url.searchParams.get("t") ?? url.searchParams.get("start"));
  return {
    provider: "youtube",
    id,
    hash: null,
    start,
    url: `https://www.youtube.com/watch?v=${id}`,
  };
}

function vimeo(url: URL, path: readonly string[]): Video | null {
  const route = path.join("/");
  let id: string | undefined;
  let hash: string | null = null;
  const plain =
    /^(?:channels\/[^/]+\/|groups\/[^/]+\/videos\/|showcase\/[^/]+\/video\/)?(\d{1,12})$/;
  const unlisted = /^(\d{1,12})\/([0-9a-f]{6,32})$/i.exec(route);
  if (path[0] === "video") {
    id = /^\d{1,12}$/.exec(path[1] ?? "")?.[0];
    hash = url.searchParams.get("h");
    if (hash !== null && !/^[0-9a-f]{6,32}$/i.test(hash)) return null;
  } else if (unlisted !== null) {
    id = unlisted[1];
    hash = unlisted[2] ?? null;
  } else {
    id = plain.exec(route)?.[1];
  }
  if (id === undefined) return null;
  hash = hash?.toLowerCase() ?? null;
  return {
    provider: "vimeo",
    id,
    hash,
    start: url.hash.startsWith("#t=") ? seconds(url.hash.slice(3)) : null,
    url: `https://vimeo.com/${id}${hash === null ? "" : `/${hash}`}`,
  };
}

/**
 * The video a link names, by the server's rules (`oxleaf::schema::embed`), or `null` when no
 * provider knows it.
 */
export function parseVideo(link: string): Video | null {
  let url: URL;
  try {
    url = new URL(trimBlank(link));
  } catch {
    return null;
  }
  if (url.protocol !== "https:" && url.protocol !== "http:") return null;
  const host = url.hostname.toLowerCase().replace(/^www\./, "");
  const path = url.pathname.split("/").filter((segment) => segment !== "");
  switch (host) {
    case "youtube.com":
    case "m.youtube.com":
    case "music.youtube.com":
    case "youtube-nocookie.com":
      return youtube(url, path, false);
    case "youtu.be":
      return youtube(url, path, true);
    case "vimeo.com":
    case "player.vimeo.com":
      return vimeo(url, path);
    default:
      return null;
  }
}

/** The video an editor typed or pasted: a link copied without its scheme counts too. */
export function typedVideo(text: string): Video | null {
  return parseVideo(text) ?? parseVideo(`https://${trimBlank(text)}`);
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** The embed a value holds; `null` for no video and for a link that names none. */
export function embedOf(value: unknown): Embed | null {
  if (!isObject(value) || typeof value["url"] !== "string") return null;
  const video = parseVideo(value["url"]);
  if (video === null) return null;
  const embed = newEmbed(video);
  const { start, title, caption, poster } = value as Partial<Embed>;
  const { aspect_ratio, duration, status, fetched_at } = value as Partial<Embed>;
  return {
    ...embed,
    start: "start" in value ? (start ?? null) : embed.start,
    title: title ?? embed.title,
    caption: caption ?? null,
    poster: poster ?? null,
    aspect_ratio: aspect_ratio ?? embed.aspect_ratio,
    duration: duration ?? null,
    status: status ?? embed.status,
    fetched_at: fetched_at ?? null,
  };
}

/** A video whose metadata nobody has asked for yet. */
export function newEmbed(video: Video): Embed {
  return {
    provider: video.provider,
    id: video.id,
    url: video.url,
    start: video.start,
    hash: video.hash,
    title: "",
    caption: null,
    aspect_ratio: "16/9",
    duration: null,
    poster: null,
    status: "pending",
    fetched_at: null,
  };
}

/** The link of an embed with its start time in it, as an editor would copy it. */
export function embedLink(embed: Embed): string {
  if (embed.start === null) return embed.url;
  return embed.provider === "vimeo"
    ? `${embed.url}#t=${String(embed.start)}s`
    : `${embed.url}&t=${String(embed.start)}s`;
}

/** Seconds as `1:30` or `1:02:03`. */
export function clockTime(total: number): string {
  const parts = [Math.floor(total / 3600), Math.floor(total / 60) % 60, total % 60];
  const [hours, ...rest] = parts;
  const shown = hours === 0 ? rest : parts;
  return shown
    .map((part, index) => (index === 0 ? String(part) : String(part).padStart(2, "0")))
    .join(":");
}

/**
 * `current` with the metadata of `found`, a resolution of the same video. What the editor chose
 * stays: the title, the caption, the start and a poster of their own, which only `resetPoster`
 * gives up.
 */
export function withMetadata(current: unknown, found: Embed, resetPoster = false): unknown {
  const embed = embedOf(current);
  if (embed === null || embed.url !== found.url) return current;
  const own = embed.poster?.source === "custom" && !resetPoster;
  const former = resetPoster ? null : embed.poster;
  return {
    ...found,
    start: embed.start,
    title: trimBlank(embed.title) === "" ? found.title : embed.title,
    caption: embed.caption,
    poster: own ? embed.poster : (found.poster ?? former),
  };
}

/** The members of an embed that a write takes; `fetched_at` names the metadata it is based on. */
const WRITTEN = ["url", "start", "title", "caption", "poster", "fetched_at"];

/** An embed as a write takes it: the server adds the metadata itself. */
export function writtenEmbed(value: unknown): unknown {
  if (!isObject(value)) return value;
  return Object.fromEntries(Object.entries(value).filter(([member]) => WRITTEN.includes(member)));
}

/**
 * A rich text document with the attributes of every `embed` node replaced; the parts without a
 * change keep their identity.
 */
export function mapEmbedNodes(doc: unknown, change: (attrs: unknown) => unknown): unknown {
  if (!isObject(doc)) return doc;
  if (doc["type"] === "embed") {
    const attrs = change(doc["attrs"]);
    return attrs === doc["attrs"] ? doc : { ...doc, attrs };
  }
  const content = doc["content"];
  if (!Array.isArray(content)) return doc;
  const next = (content as unknown[]).map((child) => mapEmbedNodes(child, change));
  return next.every((child, index) => child === content[index]) ? doc : { ...doc, content: next };
}

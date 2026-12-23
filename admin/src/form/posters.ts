// The posters of a form's videos. After a save the server copies a video's image from its provider
// and puts it into the draft in the user's name, which makes a newer version. The form takes such a
// version in by itself: nobody changed anything the user could object to.

import type { SchemaDescription } from "../data/schema";
import { equal } from "../lib/equal";
import { normalizeDoc } from "../richtext/normalize";
import { classify, merge } from "../state/conflict";
import { embedOf, type Embed } from "./embed";
import { mapEmbeds, mapFields } from "./known";
import type { LeafFormValues } from "./types";
import { trimBlank } from "./validation/rules";

/** What identifies the document a form is about. */
export interface DocumentType {
  schema: SchemaDescription;
  contentType: string;
}

function embedsOf({ schema, contentType }: DocumentType, values: LeafFormValues): Embed[] {
  const found: Embed[] = [];
  mapFields(schema, contentType, values.fields, (field, value) =>
    mapEmbeds(field, value, (stored) => {
      const embed = embedOf(stored);
      if (embed !== null) found.push(embed);
      return stored;
    }),
  );
  return found;
}

/** Whether an image may be on its way: a video has none, or its provider's, which a refresh renews. */
export function awaitsPoster(type: DocumentType, values: LeafFormValues): boolean {
  return embedsOf(type, values).some((embed) => embed.poster?.source !== "custom");
}

/** How long the server certainly still has the details of a video: an hour less than it keeps them. */
const DETAILS_MS = 23 * 60 * 60 * 1000;

/**
 * The links of the videos that came from another document, as a paste brings them, and whose
 * details the server no longer has. A save takes no details from a form, so it would lose them.
 */
export function forgottenVideos(
  type: DocumentType,
  base: LeafFormValues,
  mine: LeafFormValues,
  now: Date,
): string[] {
  const here = new Set(embedsOf(type, base).map((embed) => embed.url));
  const forgotten = embedsOf(type, mine).filter(
    ({ url, fetched_at: at }) =>
      !here.has(url) && at !== null && now.getTime() - Date.parse(at) > DETAILS_MS,
  );
  return [...new Set(forgotten.map((embed) => embed.url))];
}

/** An embed without what the server alone decides. */
function comparableEmbed(stored: unknown): unknown {
  const embed = embedOf(stored);
  if (embed === null) return stored;
  return {
    url: embed.url,
    start: embed.start,
    title: trimBlank(embed.title),
    caption: trimBlank(embed.caption ?? ""),
    poster: embed.poster?.source === "custom" ? embed.poster.asset : null,
  };
}

/** The values with every video that way, for comparing two versions. */
function comparable({ schema, contentType }: DocumentType, values: LeafFormValues): LeafFormValues {
  const fields = mapFields(schema, contentType, values.fields, (field, value) => {
    const doc = field.type === "rich-text" ? normalizeDoc(value) : value;
    return mapEmbeds(field, doc, comparableEmbed);
  });
  return { ...values, fields };
}

/**
 * The form's `mine` over the newer version `theirs`, when that differs from `base` in the videos'
 * provider images alone; `null` when it holds any other change. The images go into the videos the
 * user did not replace. A rich text that the user is editing stays as it is: the server keeps the
 * image of a video in it.
 */
export function withPosters(
  type: DocumentType,
  base: LeafFormValues,
  mine: LeafFormValues,
  theirs: LeafFormValues,
): LeafFormValues | null {
  if (!equal(comparable(type, base), comparable(type, theirs))) return null;
  if (mine === base || equal(mine, base)) return theirs;
  // Only the provider's images: a custom one belongs to the video it was chosen for.
  const posters = new Map(
    embedsOf(type, theirs).flatMap(({ url, poster }) =>
      poster?.source === "provider" ? [[url, poster] as const] : [],
    ),
  );
  const fields = mapFields(type.schema, type.contentType, mine.fields, (field, value) => {
    const embed = field.type === "embed" ? embedOf(value) : null;
    if (embed === null || embed.poster?.source === "custom") return value;
    const poster = posters.get(embed.url);
    return poster === undefined ? value : { ...embed, poster };
  });
  return merge({ ...mine, fields }, theirs, classify(base, mine, theirs));
}

// The rules of an embed on write, in the browser: those of an embed field and of an `embed` node in
// rich text. The metadata is the server's own and never part of a write, so it is not checked.

import { MAX_CAPTION, MAX_START, MAX_TITLE, parseVideo } from "../embed";
import type { Problem } from "../types";
import { codePoints, hasControlCharacter, identifier, integer, trimBlank } from "./rules";

export interface EmbedCheck {
  /** The problems of the save tier, in the server's order. */
  problems: { key: string; args: Problem["args"] }[];
  /** Whether the video has no title, which publishing refuses. */
  untitled: boolean;
  /** The poster's asset. */
  poster: string | null;
}

/** The `poster` member: an asset identifier or `{ asset, source }`; `undefined` for another form. */
function posterOf(value: unknown): string | null | undefined {
  if (value === null || value === undefined) return null;
  if (typeof value === "string") return identifier(value) ?? undefined;
  if (typeof value !== "object") return undefined;
  const { asset, source } = value as Record<string, unknown>;
  const known = source === undefined || source === "custom" || source === "provider";
  return (known ? identifier(asset) : null) ?? undefined;
}

/** The checks of an embed object; `malformed` for a member of the wrong type. */
export function checkEmbed(object: Record<string, unknown>): EmbedCheck | "malformed" | "provider" {
  const text = (member: string): string | undefined => {
    const value = object[member] ?? "";
    return typeof value === "string" ? trimBlank(value) : undefined;
  };
  const url = text("url");
  const title = text("title");
  const caption = text("caption");
  const poster = posterOf(object["poster"]);
  const start = object["start"] ?? 0;
  const seconds = integer(start);
  if (
    url === undefined ||
    title === undefined ||
    caption === undefined ||
    poster === undefined ||
    seconds === null ||
    seconds < 0 ||
    seconds > MAX_START
  ) {
    return "malformed";
  }
  if (parseVideo(url) === null) return "provider";
  const problems: EmbedCheck["problems"] = [];
  if (codePoints(title) > MAX_TITLE) {
    problems.push({ key: "validation.maxLength", args: { max: MAX_TITLE } });
  }
  if (codePoints(caption) > MAX_CAPTION) {
    problems.push({ key: "validation.maxLength", args: { max: MAX_CAPTION } });
  }
  if (hasControlCharacter(title) || hasControlCharacter(caption)) {
    problems.push({ key: "validation.controlCharacter", args: {} });
  }
  return { problems, untitled: title === "", poster };
}

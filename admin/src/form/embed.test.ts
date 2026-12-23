import { expect, test } from "vitest";
import type { FieldDescription, SchemaDescription } from "../data/schema";
import { contentTypeOf } from "../data/schema";
import { id, uxDocument, videoSchema } from "../../tests/ux";
import { clockTime, embedLink, embedOf, parseVideo, typedVideo, withMetadata } from "./embed";
import { createLeafForm } from "./model";
import { withPosters } from "./posters";
import { createRefStore } from "./refs";
import { validate } from "./validation";

const YOUTUBE = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
const AT = "2026-12-02T09:00:00Z";
const POSTER = { asset: id("asset.heroMountains"), source: "provider" as const };

/** The video as `embed_resolve` and a stored draft have it. */
const VIDEO = {
  provider: "youtube",
  id: "dQw4w9WgXcQ",
  url: YOUTUBE,
  start: 90,
  hash: null,
  title: "Launch",
  caption: null,
  aspect_ratio: "4/3",
  duration: 212,
  poster: null,
  status: "ok" as const,
  fetched_at: AT,
};

function articleWith(video: unknown, body?: unknown) {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  const fields = { ...doc.fields, video, ...(body === undefined ? {} : { body }) };
  return { slug: doc.slug ?? "", fields };
}

function formWith(video: unknown, body?: unknown) {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  return createLeafForm({
    schema: videoSchema,
    contentType: "article",
    values: articleWith(video, body),
    baseVersion: doc.version,
    site: doc.site,
    leaf: doc.leaf,
  });
}

function named(link: string): [string, number | null] | null {
  const video = parseVideo(link);
  return video === null ? null : [video.url, video.start];
}

function problems(video: unknown, body?: unknown) {
  return validate(videoSchema, "article", articleWith(video, body), createRefStore())
    .filter(({ path }) => path.length === 1)
    .map(({ key, tier, args }) => [key, tier, args]);
}

/** A rich text with one video. */
function textWith(attrs: unknown) {
  return { type: "doc", content: [{ type: "embed", attrs }] };
}

test("the browser reads a link as the server does", () => {
  for (const link of [
    YOUTUBE,
    "https://youtu.be/dQw4w9WgXcQ",
    "https://m.youtube.com/watch?v=dQw4w9WgXcQ&feature=share",
    "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
    "https://youtube.com/shorts/dQw4w9WgXcQ",
    "http://www.youtube.com/live/dQw4w9WgXcQ",
  ]) {
    expect(named(link), link).toEqual([YOUTUBE, null]);
  }
  expect(named("https://youtu.be/dQw4w9WgXcQ?t=1m30s")).toEqual([YOUTUBE, 90]);
  expect(named("https://youtu.be/dQw4w9WgXcQ?start=90")).toEqual([YOUTUBE, 90]);
  expect(named("https://vimeo.com/channels/staffpicks/76979871")).toEqual([
    "https://vimeo.com/76979871",
    null,
  ]);
  expect(named("https://player.vimeo.com/video/76979871?h=8272103F6E#t=45s")).toEqual([
    "https://vimeo.com/76979871/8272103f6e",
    45,
  ]);
  for (const link of [
    "",
    "not a url",
    "ftp://youtu.be/dQw4w9WgXcQ",
    "https://example.com/watch?v=dQw4w9WgXcQ",
    "https://www.youtube.com/watch?v=short",
    "https://www.youtube.com/channel/UC123",
    "https://vimeo.com/about",
    "https://vimeo.com/76979871/not-a-hash",
    "https://player.vimeo.com/video/76979871?h=x",
    "youtu.be/dQw4w9WgXcQ",
  ]) {
    expect(parseVideo(link), link).toBeNull();
  }
  expect(typedVideo(" youtu.be/dQw4w9WgXcQ ")?.url).toBe(YOUTUBE);
});

test("a link shows its start time and reads back to the same video", () => {
  for (const link of [`${YOUTUBE}&t=90s`, "https://vimeo.com/76979871/8272103f6e#t=45s"]) {
    const embed = embedOf({ url: link });
    expect(embed === null ? null : embedLink(embed)).toBe(link);
  }
  expect([clockTime(5), clockTime(212), clockTime(3723)]).toEqual(["0:05", "3:32", "1:02:03"]);
});

test("metadata fills in what the editor left open and nothing else", () => {
  const found = { ...VIDEO, start: null, title: "From the provider", poster: POSTER };
  const own = { asset: id("asset.teamAda"), source: "custom" as const };

  const empty = withMetadata({ url: YOUTUBE, start: 90, title: " " }, found);
  const edited = withMetadata({ url: YOUTUBE, title: "Mine", caption: "C", poster: own }, found);
  const reset = withMetadata({ url: YOUTUBE, title: "Mine", poster: own }, found, true);
  const other = { url: "https://vimeo.com/76979871" };

  expect(empty).toMatchObject({ start: 90, title: "From the provider", poster: POSTER });
  expect(edited).toMatchObject({ title: "Mine", caption: "C", poster: own, duration: 212 });
  expect(reset).toMatchObject({ title: "Mine", poster: POSTER });
  expect(withMetadata(other, found)).toBe(other);
});

test("AC-AFORM-56 a save sends what the editor decides and the time of the metadata, in rich text too", () => {
  const body = textWith({ ...VIDEO, poster: POSTER });
  const form = formWith(VIDEO, body);

  const { video, body: sent } = form.toSaveInput().fields;

  const written = { url: YOUTUBE, start: 90, title: "Launch", caption: null, fetched_at: AT };
  expect(video).toEqual({ ...written, poster: null });
  expect(sent).toEqual({
    type: "doc",
    content: [{ type: "embed", attrs: { ...written, poster: POSTER } }],
  });
  expect(form.values.fields["video"]).toBe(VIDEO);
  form.destroy();
});

test("the browser finds the problems of a video that the server finds", () => {
  const provider = ["validation.embedProvider", "save", {}];
  const tooLong = ["validation.maxLength", "save", { max: 200 }];
  const untitled = ["validation.embedTitle", "publish", {}];

  expect(problems(null)).toEqual([]);
  expect(problems(VIDEO, textWith(VIDEO))).toEqual([]);
  expect(problems({ url: "https://example.com" })).toEqual([provider]);
  expect(problems({ url: 5 })).toEqual([["validation.type", "save", {}]]);
  expect(problems({ url: YOUTUBE, title: "a".repeat(201) })).toEqual([tooLong]);
  expect(problems({ url: YOUTUBE })).toEqual([untitled]);

  expect(problems(null, textWith({ url: "https://example.com" }))).toEqual([provider]);
  expect(problems(null, textWith({ url: YOUTUBE, title: "a".repeat(201) }))).toEqual([tooLong]);
  expect(problems(null, textWith({ url: YOUTUBE }))).toEqual([untitled]);
  expect(problems(null, textWith({ url: 5 }))).toEqual([
    ["validation.richText", "save", { reason: "invalid_attr", at: "/content/0" }],
  ]);
});

test("a field that does not allow videos refuses the node", () => {
  const schema = structuredClone<SchemaDescription>(videoSchema);
  const body = contentTypeOf(schema, "article")?.fields.find(({ handle }) => handle === "body");
  (body as FieldDescription & { options: Record<string, unknown> }).options["nodes"] = [];
  const values = articleWith(null, textWith(VIDEO));

  const found = validate(schema, "article", values, createRefStore());

  expect(found.find(({ key }) => key === "validation.richText")?.args["reason"]).toBe(
    "node_not_allowed",
  );
});

test("a version that only brought images goes under the user's edits, any other does not", () => {
  const type = { schema: videoSchema, contentType: "article" };
  // The form saved the details as it knew them; the server's own can say it in another way.
  const base = articleWith({ ...VIDEO, status: "pending", fetched_at: null });
  const theirs = articleWith({ ...VIDEO, poster: POSTER });
  const retitled = {
    ...base,
    fields: { ...base.fields, title: "Mine", video: { ...VIDEO, title: "My video" } },
  };
  const elsewhere = { ...theirs, fields: { ...theirs.fields, summary: "Someone else's" } };

  expect(withPosters(type, base, base, theirs)).toBe(theirs);
  expect(withPosters(type, base, retitled, theirs)?.fields).toMatchObject({
    title: "Mine",
    video: { title: "My video", poster: POSTER },
  });
  expect(withPosters(type, base, retitled, elsewhere)).toBeNull();
});

test("only a provider's image goes into a video, and never over the user's choice", () => {
  const type = { schema: videoSchema, contentType: "article" };
  const own = { asset: id("asset.teamAda"), source: "custom" as const };
  const renewed = { asset: id("asset.office"), source: "provider" as const };
  const mine = (values: ReturnType<typeof articleWith>, video: unknown) => ({
    ...values,
    fields: { ...values.fields, video },
  });

  // The user gave up the custom image while another video's image arrived.
  const custom = articleWith({ ...VIDEO, poster: own }, textWith(VIDEO));
  const arrived = articleWith({ ...VIDEO, poster: own }, textWith({ ...VIDEO, poster: POSTER }));
  const reset = withPosters(type, custom, mine(custom, VIDEO), arrived);
  // A refresh renews the provider's image.
  const before = articleWith({ ...VIDEO, poster: POSTER });
  const after = articleWith({ ...VIDEO, poster: renewed });
  const retitled = mine(before, { ...VIDEO, title: "Mine", poster: POSTER });

  expect(reset?.fields["video"]).toMatchObject({ poster: POSTER });
  expect(withPosters(type, before, retitled, after)?.fields["video"]).toMatchObject({
    title: "Mine",
    poster: renewed,
  });
});

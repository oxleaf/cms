import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, beforeEach, expect, test } from "vitest";
import { AdminError } from "../../data/errors";
import { setMessages, t } from "../../i18n";
import english from "../../i18n/locales/en.json";
import { conflictHandlers, createLeafConflict } from "../../state/conflict";
import { createDataStub, type Answer } from "../../../tests/stubs/data";
import { FormProviders } from "../../../tests/stubs/providers";
import { createToastStub, id, uxDocument, videoSchema } from "../../../tests/ux";
import { LeafFormView } from "../LeafFormView";
import { createLeafForm, type LeafForm } from "../model";

const URL = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
const FOUND = {
  provider: "youtube",
  id: "dQw4w9WgXcQ",
  url: URL,
  start: null,
  hash: null,
  title: "Launch",
  caption: null,
  aspect_ratio: "16/9",
  duration: 212,
  poster: null,
  status: "ok",
  fetched_at: "2026-12-02T09:00:00Z",
};
const POSTER = { asset: id("asset.heroMountains"), source: "provider" };

beforeAll(() => {
  setMessages("en", english);
});

beforeEach(() => {
  localStorage.clear();
});

const forms: LeafForm[] = [];

afterEach(() => {
  cleanup();
  for (const form of forms.splice(0)) form.destroy();
});

/** The Hello Oxleaf form with `video` in its "Video" field, and that field's group. */
function renderVideo(video: unknown, answers: Record<string, Answer> = {}, readOnly = false) {
  const doc = uxDocument("leaf.helloOxleaf@demo-en");
  const data = createDataStub({ embed_resolve: () => Promise.resolve(FOUND), ...answers });
  const toasts = createToastStub();
  const conflict = createLeafConflict({ data, toasts });
  const form = createLeafForm({
    schema: videoSchema,
    contentType: doc.content_type,
    values: { slug: doc.slug ?? "", fields: { ...doc.fields, video } },
    baseVersion: doc.version,
    site: doc.site,
    leaf: doc.leaf,
    data,
    toasts,
    ...conflictHandlers(conflict),
  });
  conflict.attach(form);
  forms.push(form);
  render(
    <FormProviders data={data} schema={videoSchema}>
      <LeafFormView
        form={form}
        title="Form"
        readOnly={readOnly}
        editShared
        groupName="Oxleaf Demo"
        leaf={form.leaf}
      />
    </FormProviders>,
  );
  const field = within(screen.getByRole("group", { name: "Video" }));
  const asked = () => data.calls.filter((call) => call.name === "embed_resolve");
  return { form, field, data, toasts, conflict, doc, asked, user: userEvent.setup() };
}

const video = (form: LeafForm) => form.getValue("fields.video");

test("AC-AFORM-55 a pasted link becomes a video at once, and its details follow", async () => {
  const answers: ((value: unknown) => void)[] = [];
  const { form, field, asked, user } = renderVideo(null, {
    embed_resolve: () => new Promise((resolve) => answers.push(resolve)),
  });

  await user.click(field.getByRole("textbox", { name: "Video link" }));
  await user.paste("youtu.be/dQw4w9WgXcQ?t=90");

  expect(video(form)).toMatchObject({ url: URL, start: 90, title: "", status: "pending" });
  expect(field.getByRole("status").textContent).toBe(t("embed.loading"));
  await waitFor(() => {
    expect(asked().map((call) => call.input)).toEqual([{ url: URL }]);
  });
  answers[0]?.(FOUND);
  await waitFor(() => {
    expect(field.getByRole("textbox", { name: "Title" })).toHaveProperty("value", "Launch");
  });
  expect(video(form)).toEqual({ ...FOUND, start: 90 });
  expect(field.getByText("YouTube · 3:32 · starts at 1:30")).toBeTruthy();
  expect(field.getByRole("textbox", { name: "Video link" })).toHaveProperty(
    "value",
    "youtu.be/dQw4w9WgXcQ?t=90",
  );
});

test("details that arrive late leave a typed title and another video alone", async () => {
  const answers: ((value: unknown) => void)[] = [];
  const { form, field, asked, user } = renderVideo(null, {
    embed_resolve: () => new Promise((resolve) => answers.push(resolve)),
  });
  const link = field.getByRole("textbox", { name: "Video link" });

  await user.click(link);
  await user.paste(URL);
  await waitFor(() => {
    expect(asked()).toHaveLength(1);
  });
  await user.clear(link);
  await user.paste("https://vimeo.com/76979871");
  answers[0]?.(FOUND);
  await user.type(field.getByRole("textbox", { name: "Title" }), "Mine");
  await waitFor(() => {
    expect(asked()).toHaveLength(2);
  });
  answers[1]?.({ ...FOUND, provider: "vimeo", id: "76979871", url: "https://vimeo.com/76979871" });

  await waitFor(() => {
    expect(field.getByRole("status").textContent).toBe("");
  });
  expect(video(form)).toMatchObject({ url: "https://vimeo.com/76979871", title: "Mine" });
});

test("a link of another site keeps its text and shows the problem", async () => {
  const { form, field, asked, user } = renderVideo(null);
  const link = field.getByRole("textbox", { name: "Video link" });

  await user.type(link, "https://example.com/video");
  await user.tab();

  expect(video(form)).toEqual({ url: "https://example.com/video" });
  expect(field.getByText(t("validation.embedProvider"))).toBeTruthy();
  expect(link.getAttribute("aria-invalid")).toBe("true");
  expect(asked()).toEqual([]);
  await user.clear(link);
  expect(video(form)).toBeNull();
});

test("a refusal of the provider is told and does not stand in the way of a save", async () => {
  const refusal = new AdminError("not_allowed_here", 422, "", { reason: "private_video" });
  const { form, field, data, user } = renderVideo(null, {
    embed_resolve: () => Promise.reject(refusal),
    leaf_update: () => Promise.resolve({ version: 9 }),
  });

  await user.click(field.getByRole("textbox", { name: "Video link" }));
  await user.paste(URL);
  await field.findByText(t("embed.private", { provider: "YouTube" }));

  expect(await form.saveNow()).toBe(true);
  const saved = data.calls.find((call) => call.name === "leaf_update")?.input as {
    fields: { video: unknown };
  };
  expect(saved.fields.video).toEqual({
    url: URL,
    start: null,
    title: "",
    caption: null,
    poster: null,
    fetched_at: null,
  });
});

test("the image of the provider takes the place of the editor's own on request", async () => {
  const own = { asset: id("asset.teamAda"), source: "custom" };
  const { form, field, user } = renderVideo(
    { ...FOUND, title: "Mine", poster: own },
    { embed_resolve: () => Promise.resolve({ ...FOUND, poster: POSTER }) },
  );

  await user.click(field.getByRole("button", { name: t("embed.refresh") }));
  await waitFor(() => {
    expect(field.getByRole("button", { name: t("embed.refresh") })).toHaveProperty(
      "disabled",
      false,
    );
  });
  expect(video(form)).toMatchObject({ title: "Mine", poster: own });

  await user.click(
    field.getByRole("button", { name: t("embed.imageReset", { provider: "YouTube" }) }),
  );
  await waitFor(() => {
    expect(video(form)).toMatchObject({ title: "Mine", poster: POSTER });
  });
});

test("a user who may not edit sees the video without controls", () => {
  const { field } = renderVideo(FOUND, {}, true);

  expect(field.queryAllByRole("button")).toEqual([]);
  for (const input of field.getAllByRole("textbox")) expect(input).toHaveProperty("disabled", true);
});

test("AC-ASTATE-34 the image that arrives after a save goes in without a word, also while typing", async () => {
  let version = 0;
  const { form, data, toasts, conflict, doc } = renderVideo(FOUND, {
    leaf_get: () =>
      Promise.resolve({
        ...uxDocument("leaf.helloOxleaf@demo-en"),
        version: version + 1,
        fields: { ...doc.fields, title: "Saved", video: { ...FOUND, poster: POSTER } },
      }),
    // The worker saved the image just before this save arrives.
    leaf_update: (input) => {
      const { base_version: base } = input as { base_version: number };
      if (data.calls.filter((call) => call.name === "leaf_update").length !== 2) {
        version = base + 1;
        return Promise.resolve({ version });
      }
      return Promise.reject(new AdminError("stale_version", 409, "", { current_version: 9 }));
    },
  });
  form.setValue("fields.title", "Saved");
  expect(await form.saveNow()).toBe(true);

  form.setValue("fields.summary", "Still typing");
  expect(await form.saveNow()).toBe(true);

  expect(conflict.getState().dialog).toBeNull();
  expect(form.getValue("fields.summary")).toBe("Still typing");
  expect(video(form)).toMatchObject({ poster: POSTER });
  expect(toasts.requested.map(({ text }) => text)).toEqual(["Changes saved", "Changes saved"]);
});

test("a renewed image that a poll took in beside a save lets the save run again", async () => {
  const renewed = { asset: id("asset.office"), source: "provider" };
  const reads: ((doc: unknown) => void)[] = [];
  const refusals: ((error: Error) => void)[] = [];
  const sent: number[] = [];
  const { form, conflict, doc } = renderVideo(
    { ...FOUND, poster: POSTER },
    {
      leaf_get: () => new Promise((resolve) => reads.push(resolve)),
      leaf_update: (input) => {
        sent.push((input as { base_version: number }).base_version);
        return sent.length === 1
          ? new Promise((_, reject) => refusals.push(reject))
          : Promise.resolve({ version: 100 });
      },
    },
  );
  form.setValue("fields.summary", "Still typing");

  const polled = conflict.newerVersion({ actor: null, at: null });
  const saved = form.saveNow();
  reads[0]?.({
    ...doc,
    version: doc.version + 1,
    fields: { ...doc.fields, video: { ...FOUND, poster: renewed } },
  });
  await polled;
  refusals[0]?.(new AdminError("stale_version", 409, "", { current_version: doc.version + 1 }));

  expect(await saved).toBe(true);
  expect(sent).toEqual([doc.version, doc.version + 1]);
  expect(conflict.getState()).toMatchObject({ dialog: null, banner: null });
  expect(form.getValue("fields.summary")).toBe("Still typing");
  expect(video(form)).toMatchObject({ poster: renewed });
});

test("a video pasted from another page asks for its details again when they are old", async () => {
  const { form, data } = renderVideo(null, {
    leaf_update: () => Promise.resolve({ version: 9 }),
  });
  const old = new Date(Date.now() - 48 * 60 * 60 * 1000).toISOString();
  form.setValue("fields.video", { ...FOUND, fetched_at: old });

  expect(await form.saveNow()).toBe(true);
  form.setValue("fields.summary", "Saved again");
  expect(await form.saveNow()).toBe(true);

  expect(data.calls.map((call) => call.name)).toEqual([
    "embed_resolve",
    "leaf_update",
    "leaf_update",
  ]);
});

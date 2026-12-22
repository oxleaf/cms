// @vitest-environment jsdom
import { afterEach, expect, test, vi } from "vitest";
import { createApp, createSSRApp, h, nextTick, reactive, shallowRef, type App } from "vue";
import { renderToString } from "vue/server-renderer";
import { OxleafEmbed, createOxleaf, type EmbedConsent } from "@oxleaf/vue";
import {
  otherVideo,
  playerDom,
  providerUrls,
  video,
  withStyles,
} from "../../core/test/fixtures/embeds.ts";
import { imageAsset, pageProps } from "../../core/test/fixtures/props.ts";
import { embedCases } from "../../core/test/fixtures/vectors.ts";

const apps: App[] = [];

function mount(initial: Record<string, unknown>, embedConsent?: EmbedConsent) {
  const props = shallowRef(initial);
  const container = document.createElement("div");
  document.body.append(container);
  const app = createApp({ render: () => h(OxleafEmbed, props.value) });
  if (embedConsent) app.use(createOxleaf({ props: () => pageProps, embedConsent }));
  apps.push(app);
  app.mount(container);
  return { container, props };
}

async function play(container: HTMLElement) {
  container.querySelector("button")?.click();
  await new Promise((resolve) => setTimeout(resolve));
}

afterEach(() => {
  for (const app of apps.splice(0)) app.unmount();
  document.body.replaceChildren();
});

test("AC-VUE-15 pressing play renders the player of every vector", async () => {
  for (const { name, embed, player } of embedCases) {
    const { container } = mount({ embed });
    if (player === null) {
      expect(container.children, name).toHaveLength(0);
      continue;
    }
    expect(container.querySelector("iframe"), name).toBeNull();
    expect(container.querySelector("button")?.textContent, name).toBe(player.title);

    await play(container);

    const actual = withStyles(container).firstElementChild as Element;
    const expected = playerDom(player.html).firstElementChild as Element;
    expect(actual.isEqualNode(expected), `${name}: ${actual.outerHTML}`).toBe(true);
    expect(document.activeElement, name).toBe(container.querySelector("iframe"));
  }
});

test("AC-VUE-16 the poster contacts no provider and the title names the button", () => {
  const { container } = mount({ embed: video, transform: "card", sizes: "50vw", class: "wide" });

  const wrapper = container.firstElementChild as HTMLElement;
  const button = wrapper.firstElementChild as HTMLButtonElement;
  const img = button.querySelector("picture img") as HTMLImageElement;
  expect(wrapper.className).toBe("wide");
  expect(button.getAttribute("type")).toBe("button");
  expect(img.getAttribute("src")).toBe(imageAsset.transforms["card"]!.src);
  expect(img.getAttribute("sizes")).toBe("50vw");
  expect(img.getAttribute("alt")).toBe("");
  expect(button.querySelector("svg")?.getAttribute("aria-hidden")).toBe("true");
  expect(button.textContent).toBe("Launch");
  expect(providerUrls(container.innerHTML)).toEqual([]);
});

test("AC-VUE-17 consent decides, and the prop goes before the plugin", async () => {
  const site = vi.fn(() => false);
  const refused = mount({ embed: video }, site).container;
  await play(refused);
  expect(site).toHaveBeenCalledExactlyOnceWith(video);
  expect(refused.querySelector("iframe")).toBeNull();

  let answer: (allowed: boolean) => void = () => {};
  const own = vi.fn(() => new Promise<boolean>((resolve) => (answer = resolve)));
  const asked = mount({ embed: video, consent: own }, site).container;
  await play(asked);
  await play(asked);
  expect(own).toHaveBeenCalledTimes(1);
  expect(site).toHaveBeenCalledTimes(1);
  expect(asked.querySelector("iframe")).toBeNull();
  answer(true);
  await vi.waitFor(() => expect(asked.querySelector("iframe")).not.toBeNull());
});

test("AC-VUE-18 another video in the same place starts with its poster", async () => {
  const { container, props } = mount({ embed: video });
  await play(container);
  expect(container.querySelector("iframe")).not.toBeNull();

  props.value = { embed: otherVideo };
  await nextTick();

  expect(container.querySelector("iframe")).toBeNull();
  expect(container.querySelector("button")?.textContent).toBe("Teaser");

  // An answer to the question about the first video does not load the second.
  let answer: (allowed: boolean) => void = () => {};
  const consent = () => new Promise<boolean>((resolve) => (answer = resolve));
  props.value = { embed: video, consent };
  await nextTick();
  await play(container);
  props.value = { embed: otherVideo, consent };
  await nextTick();
  answer(true);
  await new Promise((resolve) => setTimeout(resolve));
  expect(container.querySelector("iframe")).toBeNull();
});

test("AC-VUE-18 an embed that changes in place plays the video the visitor agreed to", async () => {
  const embed = reactive({ ...video });
  const consent = vi.fn(() => true);
  const { container } = mount({ embed, consent });

  Object.assign(embed, otherVideo);
  await nextTick();
  expect(container.querySelector("button")?.textContent).toBe("Teaser");
  await play(container);

  expect(consent).toHaveBeenCalledExactlyOnceWith(otherVideo);
  expect(container.querySelector("iframe")?.src).toContain("https://player.vimeo.com/");
});

test("AC-VUE-18 an open question about one video does not block the next", async () => {
  const answers: ((allowed: boolean) => void)[] = [];
  const consent = () => new Promise<boolean>((resolve) => answers.push(resolve));
  const { container, props } = mount({ embed: video, consent });
  await play(container);
  props.value = { embed: otherVideo, consent };
  await nextTick();

  await play(container);
  expect(answers).toHaveLength(2);
  // The old answer neither loads the new video nor ends the question about it.
  answers[0]!(true);
  await play(container);
  expect(answers).toHaveLength(2);
  expect(container.querySelector("iframe")).toBeNull();

  answers[1]!(true);
  await vi.waitFor(() => expect(container.querySelector("iframe")).not.toBeNull());
});

test("AC-VUE-19 the server renders the poster, and it hydrates without a mismatch", async () => {
  const app = () => createSSRApp({ render: () => h(OxleafEmbed, { embed: video }) });
  const html = await renderToString(app());
  expect(html).toContain("aspect-ratio:16/9");
  expect(html).not.toContain("<iframe");
  expect(providerUrls(html)).toEqual([]);

  const container = document.createElement("div");
  container.innerHTML = html;
  const before = container.innerHTML;
  const warn = vi.spyOn(console, "warn");
  const error = vi.spyOn(console, "error");
  const hydrated = app();
  apps.push(hydrated);
  hydrated.mount(container);
  expect(warn).not.toHaveBeenCalled();
  expect(error).not.toHaveBeenCalled();
  expect(container.innerHTML).toBe(before);
});

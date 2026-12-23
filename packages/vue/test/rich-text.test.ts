// @vitest-environment jsdom
import { afterEach, expect, test } from "vitest";
import { createApp, createSSRApp, h, type App } from "vue";
import { renderToString } from "vue/server-renderer";
import { OxleafEmbed, RichText, type RichTextDoc } from "@oxleaf/vue";
import { richTextHtmlCases } from "../../core/test/fixtures/vectors.ts";
import { video } from "../../core/test/fixtures/embeds.ts";
import { hostileDoc, imageAsset } from "../../core/test/fixtures/props.ts";
import { TestImage, TestLink, received } from "./fixtures/components.ts";

const apps: App[] = [];

function mount(props: Record<string, unknown>): HTMLElement {
  const container = document.createElement("div");
  const app = createApp({ render: () => h(RichText, props) });
  apps.push(app);
  app.mount(container);
  return container;
}

afterEach(() => {
  for (const app of apps.splice(0)) app.unmount();
  received.link.length = 0;
  received.image.length = 0;
});

function parse(html: string): Node[] {
  const template = document.createElement("template");
  template.innerHTML = html;
  return [...template.content.childNodes];
}

test("AC-VUE-05 RichText renders the DOM of the HTML of every vector", () => {
  for (const vector of richTextHtmlCases) {
    const container = mount({
      doc: vector.resolved,
      imageTransform: vector.image_transform ?? undefined,
    });
    const wrapper = container.firstElementChild as HTMLElement;
    const expected = parse(vector.html);
    const actual = [...wrapper.childNodes];

    expect(actual.length, vector.name).toBe(expected.length);
    actual.forEach((node, index) => {
      const same = node.isEqualNode(expected[index] as Node);
      expect(same, `${vector.name}: ${wrapper.innerHTML} != ${vector.html}`).toBe(true);
    });
  }
});

test("AC-VUE-06 mapped components render links and images", () => {
  const doc: RichTextDoc = {
    type: "doc",
    content: [
      {
        type: "paragraph",
        content: [
          {
            type: "text",
            text: "Contact",
            marks: [{ type: "link", attrs: { href: "/contact", leaf: null, new_tab: false } }],
          },
        ],
      },
      { type: "image", attrs: { asset: imageAsset } },
    ],
  };

  const container = mount({ doc, marks: { link: TestLink }, nodes: { image: TestImage } });

  expect(received.link.map((mark) => mark.kind === "mark" && mark.attrs["href"])).toEqual([
    "/contact",
  ]);
  expect(container.querySelector('[data-test="link"]')?.textContent).toBe("Contact");
  expect(
    received.image.map(
      (node) => node.kind === "node" && (node.attrs["asset"] as { id: string }).id,
    ),
  ).toEqual([imageAsset.id]);
  expect(container.querySelectorAll("a, img")).toHaveLength(0);
});

test("AC-VUE-07 a null document renders the empty wrapper with its field and class", () => {
  const container = mount({ doc: null, tag: "section", class: "prose", field: "body" });

  expect(container.children).toHaveLength(1);
  const section = container.firstElementChild as HTMLElement;
  expect(section.tagName).toBe("SECTION");
  expect(section.getAttribute("class")).toBe("prose");
  expect(section.getAttribute("data-oxleaf-field")).toBe("body");
  expect(section.childNodes).toHaveLength(0);
});

function unsafe(root: ParentNode): string[] {
  const problems = [...root.querySelectorAll("iframe, script, a")].map(
    (element) => element.tagName,
  );
  for (const element of root.querySelectorAll("*")) {
    for (const attribute of element.attributes)
      if (attribute.name.startsWith("on")) problems.push(attribute.name);
  }
  return problems;
}

test("AC-VUE-08 a hostile document renders without unsafe elements or attributes", async () => {
  const container = mount({ doc: hostileDoc });
  expect(unsafe(container)).toEqual([]);

  const html = await renderToString(
    createSSRApp({ render: () => h(RichText, { doc: hostileDoc }) }),
  );
  expect(unsafe(parse(html)[0] as Element)).toEqual([]);
  expect(html).not.toMatch(/<(iframe|script|a)[\s>]/);
});

test("AC-VUE-20 a video is the player of OxleafEmbed, in a figure when it has a caption", () => {
  const plain = { ...video, caption: null };
  const doc: RichTextDoc = {
    type: "doc",
    content: [
      { type: "embed", attrs: { embed: plain } },
      { type: "embed", attrs: { embed: { ...video, caption: "On stage" } } },
      { type: "embed", attrs: { embed: { ...video, id: "short", caption: "Nothing" } } },
    ],
  };

  const wrapper = mount({ doc, imageTransform: "card" }).firstElementChild as HTMLElement;

  const player = document.createElement("div");
  const app = createApp({ render: () => h(OxleafEmbed, { embed: plain, transform: "card" }) });
  apps.push(app);
  app.mount(player);
  expect(wrapper.innerHTML).toBe(
    `${player.innerHTML}<figure>${player.innerHTML}<figcaption>On stage</figcaption></figure>`,
  );
  expect(wrapper.querySelector("iframe")).toBeNull();
});

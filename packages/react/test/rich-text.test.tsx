// @vitest-environment jsdom
import { afterEach, expect, test } from "vitest";
import { renderToString } from "react-dom/server";
import { OxleafEmbed, RichText, type RichTextDoc } from "@oxleaf/react";
import { richTextHtmlCases } from "../../core/test/fixtures/vectors.ts";
import { video } from "../../core/test/fixtures/embeds.ts";
import { hostileDoc, imageAsset } from "../../core/test/fixtures/props.ts";
import { TestImage, TestLink, received } from "./fixtures/components.tsx";
import { cleanup, render } from "./fixtures/render.tsx";

afterEach(() => {
  cleanup();
  received.link.length = 0;
  received.image.length = 0;
});

function parse(html: string): Node[] {
  const template = document.createElement("template");
  template.innerHTML = html;
  return [...template.content.childNodes];
}

test("AC-REACT-05 RichText renders the DOM of the HTML of every vector", () => {
  expect(richTextHtmlCases.length).toBeGreaterThan(0);
  for (const vector of richTextHtmlCases) {
    const { container } = render(
      <RichText doc={vector.resolved} imageTransform={vector.image_transform ?? undefined} />,
    );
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

test("AC-REACT-06 mapped components render links and images", () => {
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

  const { container } = render(
    <RichText doc={doc} marks={{ link: TestLink }} nodes={{ image: TestImage }} />,
  );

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

test("AC-REACT-07 a null document renders the empty wrapper with its field and class", () => {
  const { container } = render(<RichText doc={null} as="section" className="prose" field="body" />);

  expect(container.children).toHaveLength(1);
  const section = container.firstElementChild as HTMLElement;
  expect(section.tagName).toBe("SECTION");
  expect(section.getAttribute("class")).toBe("prose");
  expect(section.getAttribute("data-oxleaf-field")).toBe("body");
  expect(section.attributes).toHaveLength(2);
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

test("AC-REACT-08 a hostile document renders without unsafe elements or attributes", () => {
  const { container } = render(<RichText doc={hostileDoc} />);
  expect(container.children).toHaveLength(1);
  expect(unsafe(container)).toEqual([]);

  const html = renderToString(<RichText doc={hostileDoc} />);
  expect(html).toContain("Title");
  expect(unsafe(parse(html)[0] as Element)).toEqual([]);
  expect(html).not.toMatch(/<(iframe|script|a)[\s>]/);
});

test("AC-REACT-21 a video is the player of OxleafEmbed, in a figure when it has a caption", () => {
  const plain = { ...video, caption: null };
  const doc: RichTextDoc = {
    type: "doc",
    content: [
      { type: "embed", attrs: { embed: plain } },
      { type: "embed", attrs: { embed: { ...video, caption: "On stage" } } },
      { type: "embed", attrs: { embed: { ...video, id: "short", caption: "Nothing" } } },
    ],
  };

  const { container } = render(<RichText doc={doc} imageTransform="card" />);
  const player = render(<OxleafEmbed embed={plain} transform="card" />).container.innerHTML;

  expect(container.firstElementChild?.innerHTML).toBe(
    `${player}<figure>${player}<figcaption>On stage</figcaption></figure>`,
  );
  expect(container.querySelector("iframe")).toBeNull();
});

import { expect, test } from "vitest";
import {
  resolveRichText,
  toRichTextTree,
  type RichTextDoc,
  type RichTextTreeNode,
} from "@oxleaf/core";
import { richTextCases } from "./fixtures/vectors.ts";
import { hostileDoc } from "./fixtures/props.ts";

const link = { type: "link", attrs: { href: "/contact", leaf: null, new_tab: false } } as const;

test("AC-CORE-10 marks wrap their run and every node has its key", () => {
  const doc: RichTextDoc = {
    type: "doc",
    content: [
      {
        type: "paragraph",
        content: [
          { type: "text", text: "plain ", marks: [link] },
          { type: "text", text: "bold", marks: [link, { type: "bold" }] },
        ],
      },
    ],
  };

  expect(toRichTextTree(doc)).toEqual([
    {
      kind: "node",
      key: "0",
      type: "paragraph",
      attrs: {},
      children: [
        {
          kind: "mark",
          key: "0.0",
          type: "link",
          attrs: { href: "/contact", leaf: null, new_tab: false },
          children: [
            { kind: "text", key: "0.0.0", text: "plain " },
            {
              kind: "mark",
              key: "0.0.1",
              type: "bold",
              attrs: {},
              children: [{ kind: "text", key: "0.0.1.0", text: "bold" }],
            },
          ],
        },
      ],
    },
  ]);
});

function keyProblems(nodes: RichTextTreeNode[], parent: string): string[] {
  return nodes.flatMap((node, index) => {
    const expected = parent === "" ? String(index) : `${parent}.${index}`;
    const own = node.key === expected ? [] : [`${node.key} should be ${expected}`];
    return node.kind === "text" ? own : [...own, ...keyProblems(node.children, node.key)];
  });
}

test("AC-CORE-11 the tree of every vector is stable and keyed by position", () => {
  for (const vector of richTextCases) {
    const first = toRichTextTree(vector.resolved);
    const second = toRichTextTree(vector.resolved);

    expect(second, vector.name).toEqual(first);
    expect(keyProblems(first, ""), vector.name).toEqual([]);
  }
});

test("AC-CORE-12 the tree renders less for values and nodes it cannot use", () => {
  for (const value of [null, undefined, "x", { type: "paragraph" }]) {
    expect(toRichTextTree(value as unknown as RichTextDoc)).toEqual([]);
  }

  const tree = toRichTextTree(hostileDoc);
  const json = JSON.stringify(tree);

  for (const needle of ["iframe", "onclick", "javascript"]) expect(json).not.toContain(needle);
  const heading = tree.find((node) => node.kind === "node" && node.type === "heading");
  expect(heading && heading.kind === "node" ? heading.attrs : null).toEqual({ level: 6 });
  const all = (nodes: RichTextTreeNode[]): RichTextTreeNode[] =>
    nodes.flatMap((node) => (node.kind === "text" ? [node] : [node, ...all(node.children)]));
  expect(all(tree).some((node) => node.kind === "node" && node.type === "image")).toBe(false);
  expect(all(tree).some((node) => node.kind === "mark" && node.type === "link")).toBe(false);
  expect(tree.map((node) => node.kind === "node" && node.type)).toEqual([
    "paragraph",
    "heading",
    "paragraph",
  ]);
});

test("AC-CORE-13 resolveRichText gives the resolved document of every vector", () => {
  for (const vector of richTextCases) {
    expect(resolveRichText(vector.stored, vector.refs), vector.name).toEqual(vector.resolved);
  }
});

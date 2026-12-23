import { embedMarkup } from "../embed.js";
import { deepEqual, isObject, own, string, type JsonObject } from "../json.js";
import type {
  EmbedValue,
  RichTextDoc,
  RichTextMarkType,
  RichTextNodeType,
  RichTextTreeNode,
} from "../types.js";
import { sanitizeUrl } from "../url.js";
import { normalizeDoc } from "./normalize.js";
import { linkedAsset } from "./resolve.js";

function link(attrs: unknown): JsonObject | undefined {
  const href = string(own(attrs, "href"));
  const clean = href === undefined ? null : sanitizeUrl(href, "link");
  if (clean === null) return undefined;
  const leaf = string(own(attrs, "leaf")) ?? null;
  const asset = linkedAsset(own(attrs, "asset"));
  return {
    href: clean,
    leaf,
    new_tab: own(attrs, "new_tab") === true,
    ...(asset === undefined ? {} : { asset }),
  };
}

function asArray(value: unknown): JsonObject[] {
  return Array.isArray(value) ? (value as JsonObject[]) : [];
}

function key(parent: string, index: number): string {
  return parent === "" ? String(index) : `${parent}.${index}`;
}

class TreeBuilder {
  blocks(nodes: JsonObject[], parent: string): RichTextTreeNode[] {
    return nodes.map((node, index) => this.node(node, key(parent, index)));
  }

  private node(node: JsonObject, at: string): RichTextTreeNode {
    const type = node["type"] as RichTextNodeType;
    const attrs = isObject(node["attrs"]) ? { ...node["attrs"] } : {};
    const content = asArray(node["content"]);
    const children =
      type === "paragraph" || type === "heading" || type === "codeBlock"
        ? this.inline(content, at)
        : this.blocks(content, at);
    return { kind: "node", key: at, type, attrs, children };
  }

  /** Inline siblings with a stack of open marks, so a mark over several nodes is one tree node. */
  private inline(nodes: JsonObject[], parent: string): RichTextTreeNode[] {
    const root: RichTextTreeNode[] = [];
    // Each open mark with the list its children go to; the bottom entry is the parent itself.
    const stack: { mark: JsonObject | null; children: RichTextTreeNode[]; key: string }[] = [
      { mark: null, children: root, key: parent },
    ];
    for (const node of nodes) {
      const wanted = asArray(node["marks"]);
      let shared = 0;
      while (
        shared < wanted.length &&
        shared + 1 < stack.length &&
        deepEqual(stack[shared + 1]?.mark, wanted[shared])
      ) {
        shared += 1;
      }
      stack.length = shared + 1;
      for (const mark of wanted.slice(shared)) {
        const top = stack[stack.length - 1] as (typeof stack)[number];
        const at = key(top.key, top.children.length);
        const children: RichTextTreeNode[] = [];
        top.children.push({
          kind: "mark",
          key: at,
          type: mark["type"] as RichTextMarkType,
          attrs: isObject(mark["attrs"]) ? { ...mark["attrs"] } : {},
          children,
        });
        stack.push({ mark, children, key: at });
      }
      const top = stack[stack.length - 1] as (typeof stack)[number];
      const at = key(top.key, top.children.length);
      if (node["type"] === "text") {
        top.children.push({ kind: "text", key: at, text: node["text"] as string });
      } else {
        const attrs = isObject(node["attrs"]) ? { ...node["attrs"] } : {};
        top.children.push({
          kind: "node",
          key: at,
          type: node["type"] as RichTextNodeType,
          attrs,
          children: [],
        });
      }
    }
    return root;
  }
}

/**
 * The element structure of a rich text document as a tree, for a renderer that creates elements
 * from it. Marks wrap their run as tree nodes, nested the way an HTML serializer nests them, and
 * every node carries a stable key. The document is checked again on the way: unknown or misplaced
 * nodes, unknown marks and attributes, link marks whose `href` is not a safe link, images without
 * an image asset and embeds without a video are left out. A value that is not a document gives `[]`. It never throws
 * and does not resolve references.
 */
export function toRichTextTree(doc: RichTextDoc | null | undefined): RichTextTreeNode[] {
  try {
    const normalized = normalizeDoc(doc, {
      link,
      image: (attrs) => {
        const asset = own(attrs, "asset");
        return own(asset, "kind") === "image" ? asset : undefined;
      },
      embed: (attrs) => {
        const embed = own(attrs, "embed");
        return embedMarkup(embed as EmbedValue) === null ? undefined : embed;
      },
    });
    if (normalized === undefined) return [];
    return new TreeBuilder().blocks(asArray(normalized["content"]), "");
  } catch {
    return [];
  }
}

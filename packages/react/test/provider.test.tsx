// @vitest-environment jsdom
import { afterEach, expect, test, vi } from "vitest";
import type { ReactNode } from "react";
import {
  OxleafBlocks,
  OxleafProvider,
  useLayoutLeaf,
  useLeaf,
  useSite,
  type Block,
  type BlockComponentProps,
  type LeafProps,
  type NotFoundProps,
} from "@oxleaf/react";
import { blockAttrs } from "@oxleaf/core";
import { notFoundProps, pageProps } from "../../core/test/fixtures/props.ts";
import { blocks } from "./fixtures/components.tsx";
import { cleanup, render, rerender } from "./fixtures/render.tsx";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function tree(value: LeafProps | NotFoundProps, page: ReactNode) {
  return (
    <OxleafProvider value={value} blocks={blocks}>
      {page}
    </OxleafProvider>
  );
}

function BlocksPage() {
  return <OxleafBlocks blocks={useLeaf().fields["blocks"] as Block[]} />;
}

function withBlocks(list: unknown[]): LeafProps {
  return { ...pageProps, fields: { ...pageProps.fields, blocks: list } };
}

const pageBlocks = pageProps.fields["blocks"] as Block[];

test("AC-REACT-01 blocks render in order on their own root elements, without a wrapper", () => {
  const { container } = render(tree(pageProps, <BlocksPage />));

  const children = [...container.children];
  expect(children.map((element) => element.tagName)).toEqual(["BLOCKQUOTE", "DIV", "BLOCKQUOTE"]);
  children.forEach((element, index) => {
    expect(element.getAttribute("data-oxleaf-uid")).toBe(pageBlocks[index]!._uid);
    expect(element.getAttribute("data-oxleaf-block")).toBe(pageBlocks[index]!._type);
    expect(element.parentElement).toBe(container);
  });
});

test("AC-REACT-02 reordered blocks keep their DOM nodes", () => {
  const { container, root } = render(tree(pageProps, <BlocksPage />));
  const before = new Map(
    [...container.children].map((element) => [element.getAttribute("data-oxleaf-uid"), element]),
  );

  rerender(root, tree(withBlocks([pageBlocks[2], pageBlocks[0], pageBlocks[1]]), <BlocksPage />));

  const after = [...container.children];
  expect(after.map((element) => element.getAttribute("data-oxleaf-uid"))).toEqual([
    pageBlocks[2]!._uid,
    pageBlocks[0]!._uid,
    pageBlocks[1]!._uid,
  ]);
  for (const element of after)
    expect(element).toBe(before.get(element.getAttribute("data-oxleaf-uid")));
});

test("AC-REACT-03 a block without a component warns once; a fallback renders it", () => {
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  const unknown = { _uid: "u-unknown", _type: "unknown-block", label: "?" };
  const list = [pageBlocks[0], unknown, pageBlocks[2]];
  const first = render(tree(withBlocks(list), <BlocksPage />));

  rerender(first.root, tree(withBlocks([...list]), <BlocksPage />));

  expect(
    [...first.container.children].map((element) => element.getAttribute("data-oxleaf-block")),
  ).toEqual(["quote", "quote"]);
  expect(warn).toHaveBeenCalledTimes(1);
  expect(String(warn.mock.calls[0]?.[0])).toContain("unknown-block");

  const seen: BlockComponentProps<any>[] = [];
  function Fallback(props: BlockComponentProps<any>) {
    seen.push(props);
    return <aside>fallback</aside>;
  }
  function FallbackPage() {
    return <OxleafBlocks blocks={useLeaf().fields["blocks"] as Block[]} fallback={Fallback} />;
  }
  const second = render(tree(withBlocks(list), <FallbackPage />));

  expect(second.container.querySelectorAll("aside")).toHaveLength(1);
  expect(seen).toEqual([{ block: unknown, attrs: blockAttrs(unknown) }]);
  expect(warn).toHaveBeenCalledTimes(1);
});

test("AC-REACT-04 nested blocks render through the provider's block map", () => {
  const text = (uid: string) => ({
    _uid: uid,
    _type: "text",
    body: { type: "doc", content: [{ type: "paragraph", content: [{ type: "text", text: uid }] }] },
  });
  const columns = {
    _uid: "c0",
    _type: "columns",
    columns: [
      { _uid: "c1", _type: "column", content: [text("t1")] },
      { _uid: "c2", _type: "column", content: [text("t2")] },
    ],
  };

  const { container } = render(tree(withBlocks([columns]), <BlocksPage />));

  expect(
    [...container.querySelectorAll("[data-oxleaf-block]")].map((element) =>
      element.getAttribute("data-oxleaf-block"),
    ),
  ).toEqual(["columns", "column", "text", "column", "text"]);
});

test("AC-REACT-11 useLeaf follows the provider's value", () => {
  function Title() {
    return <h1>{useLeaf().leaf.title}</h1>;
  }
  const { container, root } = render(tree(pageProps, <Title />));
  expect(container.querySelector("h1")?.textContent).toBe("About us");

  rerender(
    root,
    tree({ ...pageProps, leaf: { ...pageProps.leaf, title: "About the team" } }, <Title />),
  );

  expect(container.querySelector("h1")?.textContent).toBe("About the team");
});

test("AC-REACT-12 the hooks need the provider, and useLeaf needs a leaf", () => {
  const errors: unknown[] = [];
  function Bare() {
    try {
      useLeaf();
    } catch (error) {
      errors.push(error);
    }
    return <p />;
  }
  render(<Bare />);

  expect(errors).toHaveLength(1);
  expect((errors[0] as Error).message).toContain("render inside <OxleafProvider> first");

  const seen: Record<string, unknown> = {};
  function NotFound() {
    try {
      useLeaf();
    } catch (error) {
      seen["leaf"] = error;
    }
    seen["site"] = useSite().handle;
    seen["menu"] = useLayoutLeaf("menu");
    seen["nope"] = useLayoutLeaf("nope");
    return <p />;
  }
  render(tree(notFoundProps, <NotFound />));

  expect((seen["leaf"] as Error).message).toContain("this page has no leaf");
  expect(seen["site"]).toBe(notFoundProps.site.handle);
  expect(seen["menu"]).toBe(notFoundProps.layout["menu"]);
  expect(seen["nope"]).toBeNull();
});

// @vitest-environment jsdom
import { afterEach, expect, test, vi } from "vitest";
import { createApp, defineComponent, h, nextTick, shallowRef, type App, type Component } from "vue";
import {
  OxleafBlocks,
  createOxleaf,
  useLayoutLeaf,
  useLeaf,
  useSite,
  type Block,
  type LeafProps,
  type NotFoundProps,
} from "@oxleaf/vue";
import { notFoundProps, pageProps } from "../../core/test/fixtures/props.ts";
import { blocks } from "./fixtures/components.ts";

const apps: App[] = [];

function mount(
  root: Component,
  props: LeafProps | NotFoundProps | ReturnType<typeof shallowRef<LeafProps>>,
) {
  const container = document.createElement("div");
  document.body.append(container);
  const source = typeof props === "object" && "value" in props ? props : shallowRef(props);
  const app = createApp(root).use(createOxleaf({ props: source as never, blocks }));
  apps.push(app);
  app.mount(container);
  return { container, source };
}

afterEach(() => {
  for (const app of apps.splice(0)) app.unmount();
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

const BlocksPage = defineComponent({
  setup() {
    const leaf = useLeaf();
    return () => h(OxleafBlocks, { blocks: leaf.value.fields["blocks"] as Block[] });
  },
});

function withBlocks(list: unknown[]): LeafProps {
  return { ...pageProps, fields: { ...pageProps.fields, blocks: list } };
}

const pageBlocks = pageProps.fields["blocks"] as Block[];

test("AC-VUE-01 blocks render in order on their own root elements, without a wrapper", () => {
  const { container } = mount(BlocksPage, pageProps);

  const children = [...container.children];
  expect(children.map((element) => element.tagName)).toEqual(["BLOCKQUOTE", "DIV", "BLOCKQUOTE"]);
  children.forEach((element, index) => {
    expect(element.getAttribute("data-oxleaf-uid")).toBe(pageBlocks[index]!._uid);
    expect(element.getAttribute("data-oxleaf-block")).toBe(pageBlocks[index]!._type);
    expect(element.parentElement).toBe(container);
  });
});

test("AC-VUE-02 reordered blocks keep their DOM nodes", async () => {
  const source = shallowRef<LeafProps>(pageProps);
  const { container } = mount(BlocksPage, source);
  const before = new Map(
    [...container.children].map((element) => [element.getAttribute("data-oxleaf-uid"), element]),
  );

  source.value = withBlocks([pageBlocks[2], pageBlocks[0], pageBlocks[1]]);
  await nextTick();

  const after = [...container.children];
  expect(after.map((element) => element.getAttribute("data-oxleaf-uid"))).toEqual([
    pageBlocks[2]!._uid,
    pageBlocks[0]!._uid,
    pageBlocks[1]!._uid,
  ]);
  for (const element of after)
    expect(element).toBe(before.get(element.getAttribute("data-oxleaf-uid")));
});

test("AC-VUE-03 a block without a component warns once; a fallback renders it", async () => {
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  const unknown = { _uid: "u-unknown", _type: "unknown-block", label: "?" };
  const list = [pageBlocks[0], unknown, pageBlocks[2]];
  const source = shallowRef<LeafProps>(withBlocks(list));
  const first = mount(BlocksPage, source);

  source.value = withBlocks([...list]);
  await nextTick();

  expect(
    [...first.container.children].map((element) => element.getAttribute("data-oxleaf-block")),
  ).toEqual(["quote", "quote"]);
  expect(warn).toHaveBeenCalledTimes(1);
  expect(String(warn.mock.calls[0]?.[0])).toContain("unknown-block");

  const seen: unknown[] = [];
  const Fallback = defineComponent({
    props: { block: { type: Object, required: true } },
    setup(props) {
      return () => {
        seen.push(props.block);
        return h("aside", "fallback");
      };
    },
  });
  const FallbackPage = defineComponent({
    setup() {
      const leaf = useLeaf();
      return () =>
        h(OxleafBlocks, { blocks: leaf.value.fields["blocks"] as Block[], fallback: Fallback });
    },
  });
  const second = mount(FallbackPage, withBlocks(list));

  expect(second.container.querySelectorAll("aside")).toHaveLength(1);
  expect(seen).toEqual([unknown]);
  expect(warn).toHaveBeenCalledTimes(1);
});

test("AC-VUE-04 nested blocks render through the plugin's block map", () => {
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

  const { container } = mount(BlocksPage, withBlocks([columns]));

  expect(
    [...container.querySelectorAll("[data-oxleaf-block]")].map((element) =>
      element.getAttribute("data-oxleaf-block"),
    ),
  ).toEqual(["columns", "column", "text", "column", "text"]);
});

test("AC-VUE-11 useLeaf follows the props source", async () => {
  const Title = defineComponent({
    setup() {
      const leaf = useLeaf();
      return () => h("h1", leaf.value.leaf.title);
    },
  });
  const source = shallowRef<LeafProps>(pageProps);
  const { container } = mount(Title, source);
  expect(container.querySelector("h1")?.textContent).toBe("About us");

  source.value = { ...pageProps, leaf: { ...pageProps.leaf, title: "About the team" } };
  await nextTick();

  expect(container.querySelector("h1")?.textContent).toBe("About the team");
});

test("AC-VUE-12 the functions need the plugin, and useLeaf needs a leaf", () => {
  const errors: unknown[] = [];
  const Bare = defineComponent({
    setup() {
      try {
        useLeaf();
      } catch (error) {
        errors.push(error);
      }
      return () => h("p");
    },
  });
  const container = document.createElement("div");
  const bare = createApp(Bare);
  apps.push(bare);
  bare.mount(container);

  expect(errors).toHaveLength(1);
  expect((errors[0] as Error).message).toContain("install createOxleaf() first");

  const seen: Record<string, unknown> = {};
  const NotFound = defineComponent({
    setup() {
      try {
        useLeaf();
      } catch (error) {
        seen["leaf"] = error;
      }
      seen["site"] = useSite().value.handle;
      seen["menu"] = useLayoutLeaf("menu").value;
      seen["nope"] = useLayoutLeaf("nope").value;
      return () => h("p");
    },
  });
  mount(NotFound, notFoundProps);

  expect((seen["leaf"] as Error).message).toContain("this page has no leaf");
  expect(seen["site"]).toBe(notFoundProps.site.handle);
  expect(seen["menu"]).toBe(notFoundProps.layout["menu"]);
  expect(seen["nope"]).toBeNull();
});

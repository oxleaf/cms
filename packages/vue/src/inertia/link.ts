import { sanitizeUrl, type LinkValue, type RichTextTreeNode } from "@oxleaf/core";
import { Link } from "@inertiajs/vue3";
import { defineComponent, h, type PropType } from "vue";

interface Target {
  href: string | null;
  newTab: boolean;
  asset?: boolean;
}

function target(props: {
  href: string | null | undefined;
  newTab: boolean;
  link: LinkValue | null | undefined;
  mark: RichTextTreeNode | undefined;
}): Target {
  if (props.href !== undefined) return { href: props.href, newTab: props.newTab };
  if (props.link !== undefined) {
    const href = props.link?.href;
    return {
      href: typeof href === "string" ? href : null,
      newTab: props.link?.new_tab === true,
      asset: props.link?.type === "asset",
    };
  }
  if (props.mark !== undefined && props.mark.kind === "mark") {
    const href = props.mark.attrs["href"];
    return {
      href: typeof href === "string" ? href : null,
      newTab: props.mark.attrs["new_tab"] === true,
      asset: props.mark.attrs["asset"] !== undefined,
    };
  }
  return { href: null, newTab: false };
}

/** A path on the current origin: `/` followed by anything but a second `/` or a `\`. */
function isPath(href: string): boolean {
  return href.startsWith("/") && href[1] !== "/" && href[1] !== "\\";
}

/**
 * A link to `href` (with `newTab`), else to a link field's value (`link`), else to a rich text
 * link mark (`mark`). A page path that does not open a new tab becomes an Inertia visit; any other
 * target is a plain anchor, with `target="_blank"` and `rel="noopener noreferrer"` for a new tab.
 * The `href` is the one `sanitizeUrl` returns for the policy `link`: without a target, or with one
 * it refuses, it renders its children only.
 */
export const OxleafLink = defineComponent({
  name: "OxleafLink",
  inheritAttrs: false,
  props: {
    href: { type: String as PropType<string | null> },
    newTab: { type: Boolean, default: false },
    link: { type: Object as PropType<LinkValue | null> },
    mark: { type: Object as PropType<RichTextTreeNode> },
  },
  setup(props, { attrs, slots }) {
    return () => {
      const { href: raw, newTab, asset } = target(props);
      // Data that never passed `resolve` can hold any `href`.
      const href = raw === null ? null : sanitizeUrl(raw, "link");
      if (href === null) return slots.default?.();
      if (isPath(href) && !newTab && !asset) return h(Link, { ...attrs, href }, slots);
      // Forward attributes before setting the new-tab pair, which callers cannot override.
      const anchor = newTab
        ? { ...attrs, href, target: "_blank", rel: "noopener noreferrer" }
        : { ...attrs, href };
      return h("a", anchor, slots.default?.());
    };
  },
});

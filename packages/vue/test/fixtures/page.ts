// The test page of the frontend fixtures, in its Vue form.

import { defineComponent, h, type PropType } from "vue";
import { OxleafBlocks, useLayoutLeaf, useLeaf, type LinkValue } from "@oxleaf/vue";
import { OxleafLink } from "@oxleaf/vue/inertia";

interface MenuItem {
  _uid: string;
  label: string;
  link: LinkValue | null;
}

/** The page `Page`: the main menu, the leaf's title and its blocks. */
export const Page = defineComponent({
  name: "Page",
  props: { oxleaf: { type: Object as PropType<unknown> }, errors: { type: Object } },
  setup() {
    const leaf = useLeaf();
    const menu = useLayoutLeaf("menu");
    return () => {
      const items = ((menu.value?.fields as { items?: MenuItem[] } | undefined)?.items ??
        []) as MenuItem[];
      return h("main", [
        h(
          "nav",
          { "aria-label": "Main menu" },
          items.map((item) => h(OxleafLink, { key: item._uid, link: item.link }, () => item.label)),
        ),
        h("h1", leaf.value.leaf.title),
        h(OxleafBlocks, { blocks: leaf.value.fields["blocks"] as never }),
      ]);
    };
  },
});

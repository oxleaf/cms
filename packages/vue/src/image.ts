import { imageMarkup, type AssetRef, type ImageOptions } from "@oxleaf/core";
import { defineComponent, h, toRaw, type PropType } from "vue";

/**
 * Renders an image asset: an `img` with the transform's `src`, `srcset` and size when the asset
 * has the transform, inside a `picture` when the transform has more than one format; else the
 * original. `class` and other attributes go to the `img`. It renders nothing for no asset or one
 * that is not an image.
 */
export const OxleafImage = defineComponent({
  name: "OxleafImage",
  inheritAttrs: false,
  props: {
    asset: { type: null as unknown as PropType<AssetRef | null | undefined> },
    transform: { type: String },
    sizes: { type: String },
    loading: { type: String as PropType<"lazy" | "eager"> },
  },
  setup(props, { attrs }) {
    return () => {
      const options: ImageOptions = {};
      if (props.transform !== undefined) options.transform = props.transform;
      if (props.sizes !== undefined) options.sizes = props.sizes;
      if (props.loading !== undefined) options.loading = props.loading;
      const markup = imageMarkup(toRaw(props.asset), options);
      if (markup === null) return null;
      const { class: className, ...rest } = attrs;
      const { loading, ...img } = markup.img;
      const element = h("img", { ...img, class: className, loading, ...rest });
      if (markup.sources.length === 0) return element;
      return h("picture", [...markup.sources.map((source) => h("source", { ...source })), element]);
    };
  },
});

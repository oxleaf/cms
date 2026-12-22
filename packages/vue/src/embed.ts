import {
  embedMarkup,
  type EmbedConsent,
  type EmbedValue,
  type ImageMarkup,
  type ImageOptions,
} from "@oxleaf/core";
import {
  computed,
  defineComponent,
  h,
  nextTick,
  ref,
  toRaw,
  watch,
  type PropType,
  type VNode,
} from "vue";
import { oxleafContext } from "./plugin.js";

function posterElement({ img, sources }: ImageMarkup, style: Record<string, string>): VNode {
  const element = h("img", { ...img, style });
  if (sources.length === 0) return element;
  return h("picture", [...sources.map((source) => h("source", { ...source })), element]);
}

/**
 * Renders the player of an embed field: the poster, the title and a play button. The provider is
 * contacted only after the visitor presses play and `consent`, or the plugin's `embedConsent`,
 * allows it. `class` and other attributes go to the wrapper. It renders nothing for no embed or
 * one that names no video.
 */
export const OxleafEmbed = defineComponent({
  name: "OxleafEmbed",
  props: {
    embed: { type: null as unknown as PropType<EmbedValue | null | undefined> },
    transform: { type: String },
    sizes: { type: String },
    consent: { type: Function as PropType<EmbedConsent> },
  },
  setup(props) {
    const context = oxleafContext();
    const markup = computed(() => {
      const options: ImageOptions = {};
      if (props.transform !== undefined) options.transform = props.transform;
      if (props.sizes !== undefined) options.sizes = props.sizes;
      // Not toRaw: a change inside a reactive embed must change the player with it.
      return embedMarkup(props.embed, options);
    });
    const src = computed(() => markup.value?.iframe.src);
    const playing = ref(false);
    const frame = ref<HTMLIFrameElement | null>(null);
    // The open question for consent, if there is one.
    let asking: symbol | undefined;

    // Another video in the same place starts with its own poster and its own question.
    watch(
      src,
      () => {
        playing.value = false;
        asking = undefined;
      },
      { flush: "sync" },
    );

    async function play() {
      if (asking !== undefined) return;
      const consent = props.consent ?? context?.embedConsent;
      if (consent !== undefined) {
        const question = Symbol();
        asking = question;
        let allowed = false;
        try {
          allowed = (await consent(toRaw(props.embed) as EmbedValue)) === true;
        } finally {
          // An answer about a previous video leaves the open question alone.
          if (asking === question) asking = undefined;
          else allowed = false;
        }
        if (!allowed) return;
      }
      playing.value = true;
      // The button that had the focus is gone.
      await nextTick();
      frame.value?.focus();
    }

    return () => {
      if (markup.value === null) return null;
      const { provider, title, poster, iframe, styles } = markup.value;
      const content = playing.value
        ? h("iframe", { ...iframe, ref: frame, style: styles.iframe, allowfullscreen: "" })
        : h("button", { type: "button", style: styles.button, onClick: play }, [
            poster === null ? null : posterElement(poster, styles.poster),
            h(
              "svg",
              {
                viewBox: "0 0 68 48",
                width: "68",
                height: "48",
                "aria-hidden": "true",
                style: styles.icon,
              },
              [
                h("rect", { width: "68", height: "48", rx: "12", fill: "rgba(0,0,0,.75)" }),
                h("path", { d: "M27 14v20l18-10z", fill: "#fff" }),
              ],
            ),
            h("span", { style: styles.label }, title),
          ]);
      return h("div", { "data-oxleaf-embed": provider, style: styles.wrapper }, [content]);
    };
  },
});

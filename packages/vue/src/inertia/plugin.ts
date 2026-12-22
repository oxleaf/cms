import {
  createPreviewBridge,
  type EmbedConsent,
  type LeafProps,
  type NotFoundProps,
  type SiteStrings,
} from "@oxleaf/core";
import { router, usePage } from "@inertiajs/vue3";
import { nextTick, toRaw, watch, type Component, type Plugin } from "vue";
import { createOxleaf, type RichTextComponents } from "../plugin.js";
import { OxleafLink } from "./link.js";

type Props = LeafProps | NotFoundProps;

function pageProps(): Props {
  return toRaw(usePage().props?.["oxleaf"]) as Props;
}

/**
 * Connects the Oxleaf components to an Inertia app: `useLeaf()` and the other functions read the
 * page prop `oxleaf`, rich text links become `OxleafLink`s unless `marks.link` is given, `<html lang>`
 * follows the locale of each visited page's site, and inside the admin's preview frame the preview
 * bridge merges the unsaved form into the page's props.
 */
export function oxleafInertia(
  options: {
    blocks?: Record<string, Component>;
    /** Asked before `OxleafEmbed` loads a provider's player. */
    embedConsent?: EmbedConsent;
  } & RichTextComponents = {},
): Plugin {
  return {
    install(app) {
      app.use(
        createOxleaf({
          props: () => usePage().props?.["oxleaf"] as Props,
          strings: () => usePage().props?.["oxleafStrings"] as SiteStrings | undefined,
          blocks: options.blocks ?? {},
          ...(options.embedConsent === undefined ? {} : { embedConsent: options.embedConsent }),
          nodes: options.nodes ?? {},
          marks: { ...options.marks, link: options.marks?.link ?? OxleafLink },
        }),
      );
      if (typeof window === "undefined") return;

      // The props this entry put on the page itself; any other value is a page from the server.
      const merged = new WeakSet<object>();
      let server: Props | null = null;
      const bridge = createPreviewBridge({
        getProps: () => server,
        apply: (next) =>
          new Promise<void>((resolve) => {
            merged.add(next);
            router.replace({
              props: (current: Record<string, unknown>) => ({ ...current, oxleaf: next }),
              preserveScroll: true,
              preserveState: true,
              preserveFlash: true,
              onFinish: () => void nextTick(resolve),
            });
          }),
      });

      let stopWatching: (() => void) | null = null;
      const mount = app.mount;
      app.mount = (...args: Parameters<typeof mount>) => {
        const instance = mount(...args);
        server = pageProps() ?? null;
        stopWatching = watch(
          pageProps,
          (props) => {
            if (typeof props === "object" && props !== null && merged.has(props)) return;
            server = props ?? null;
            bridge.sync();
            // The root view sets `lang` on the first load only; a visit to another site changes it.
            const locale = server?.site?.locale;
            if (locale) document.documentElement.lang = locale;
          },
          { flush: "sync" },
        );
        bridge.start();
        return instance;
      };
      app.onUnmount(() => {
        stopWatching?.();
        bridge.stop();
      });
    },
  };
}

import {
  createPreviewBridge,
  type EmbedConsent,
  type LeafProps,
  type NotFoundProps,
  type SiteStrings,
} from "@oxleaf/core";
import { router, usePage } from "@inertiajs/react";
import { useEffect, useMemo, useState, type ComponentType, type JSX, type ReactNode } from "react";
import { OxleafScope, type BlockComponentProps, type RichTextComponents } from "../provider.js";
import { OxleafLink } from "./link.js";

type Props = LeafProps | NotFoundProps;

/** Inertia's page object, as far as this entry reads it. */
interface PageLike {
  props?: Record<string, unknown>;
}

/** The props of `OxleafInertia`. */
export type OxleafInertiaProps = {
  /** Inertia's page object, from the setup callback's props. */
  initialPage: PageLike;
  blocks?: Record<string, ComponentType<BlockComponentProps<any>>>;
  /** Asked before `OxleafEmbed` loads a provider's player. */
  embedConsent?: EmbedConsent;
  children: ReactNode;
} & RichTextComponents;

/** The page prop `oxleaf` of a page object, or null. */
function oxleafOf(page: PageLike | null | undefined): Props | null {
  const value = page?.props?.["oxleaf"];
  return typeof value === "object" && value !== null ? (value as Props) : null;
}

/**
 * The page prop `oxleaf` of the page Inertia is rendering, read while it renders, so a page never
 * sees the props of the page before it; null outside Inertia's app component.
 */
function usePageOxleaf(): Props | null {
  try {
    return oxleafOf(usePage() as PageLike);
  } catch {
    return null;
  }
}

function usePageStrings(): SiteStrings | undefined {
  try {
    return usePage().props?.["oxleafStrings"] as SiteStrings | undefined;
  } catch {
    return undefined;
  }
}

/**
 * Connects the Oxleaf components to an Inertia app: `useLeaf()` and the other hooks read the page
 * prop `oxleaf`, rich text links become `OxleafLink`s unless `marks.link` is given, `<html lang>`
 * follows the locale of each visited page's site, and inside the admin's preview frame the preview
 * bridge merges the unsaved form into the page's props. Wrap Inertia's app component in it.
 */
export function OxleafInertia({
  initialPage,
  blocks,
  embedConsent,
  nodes,
  marks,
  children,
}: OxleafInertiaProps): JSX.Element {
  const [current, setCurrent] = useState(initialPage);
  const linked = useMemo(() => ({ ...marks, link: marks?.link ?? OxleafLink }), [marks]);

  useEffect(() => {
    // The props this entry put on the page itself; any other value is a page from the server.
    const merged = new WeakSet<object>();
    let server = oxleafOf(initialPage);
    const bridge = createPreviewBridge({
      getProps: () => server,
      apply: (next) =>
        new Promise<void>((resolve) => {
          merged.add(next);
          router.replace({
            props: (props: Record<string, unknown>) => ({ ...props, oxleaf: next }),
            preserveScroll: true,
            preserveState: true,
            preserveFlash: true,
            onFinish: () => resolve(),
          });
        }),
    });

    const follow = (page: PageLike) => {
      const props = oxleafOf(page);
      setCurrent(page);
      if ((props !== null && merged.has(props)) || props === server) return;
      server = props;
      bridge.sync();
      // The root view sets `lang` on the first load only; a visit to another site changes it.
      const locale = server?.site?.locale;
      if (locale) document.documentElement.lang = locale;
    };
    type Visited = CustomEvent<{ page: PageLike }>;
    const listeners: (() => void)[] = [
      router.on("navigate", (event: Visited) => follow(event.detail.page)),
      router.on("success", (event: Visited) => follow(event.detail.page)),
      router.on("clientVisit", (event: Visited) => follow(event.detail.page)),
    ];
    bridge.start();
    return () => {
      for (const stop of listeners) stop();
      bridge.stop();
    };
  }, []);

  return (
    <OxleafScope
      value={oxleafOf(current) as Props}
      strings={current.props?.["oxleafStrings"] as SiteStrings | undefined}
      usePageStrings={usePageStrings}
      usePageValue={usePageOxleaf}
      blocks={blocks}
      embedConsent={embedConsent}
      nodes={nodes}
      marks={linked}
    >
      {children}
    </OxleafScope>
  );
}

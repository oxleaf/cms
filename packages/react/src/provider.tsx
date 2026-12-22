import { translate, type EmbedConsent, type SiteStrings, type Translate } from "@oxleaf/core";
import type {
  BlockAttrs,
  BlockHandle,
  BlockOf,
  ContentTypeHandle,
  LeafData,
  LeafProps,
  NotFoundProps,
  RichTextMarkType,
  RichTextNodeType,
  RichTextTreeNode,
  SiteProps,
} from "@oxleaf/core";
import {
  createContext,
  useContext,
  useMemo,
  useState,
  type ComponentType,
  type JSX,
  type ReactNode,
} from "react";

type Props = LeafProps | NotFoundProps;

/** What a block component gets: the block, and the attributes it spreads on its root element. */
export interface BlockComponentProps<H extends BlockHandle = BlockHandle> {
  block: BlockOf<H>;
  attrs: BlockAttrs;
}

/** Components that render rich text nodes or marks instead of the default elements. */
export interface RichTextComponents {
  nodes?: Partial<
    Record<RichTextNodeType, ComponentType<{ node: RichTextTreeNode; children?: ReactNode }>>
  >;
  marks?: Partial<
    Record<RichTextMarkType, ComponentType<{ mark: RichTextTreeNode; children?: ReactNode }>>
  >;
}

/** The props of `OxleafProvider`. */
export interface OxleafProviderProps extends RichTextComponents {
  /** The current page's props. */
  value: Props;
  /** Resolved interface strings for the current site. */
  strings?: SiteStrings;
  /** Block type handle to component. */
  blocks?: Record<string, ComponentType<BlockComponentProps<any>>>;
  /** Asked before `OxleafEmbed` loads a provider's player, unless it has a `consent` of its own. */
  embedConsent?: EmbedConsent;
  children?: ReactNode;
}

/** What the provider gives the Oxleaf components and hooks below it. */
export interface OxleafContextValue {
  value: Props;
  strings?: SiteStrings;
  usePageStrings?: () => SiteStrings | undefined;
  /**
   * A hook that returns the props of the page being rendered, when an entry knows them better
   * than `value` does (the Inertia entry reads its page); null otherwise.
   */
  usePageValue: (() => Props | null) | null;
  blocks: Record<string, ComponentType<BlockComponentProps<any>>>;
  embedConsent?: EmbedConsent;
  nodes: NonNullable<RichTextComponents["nodes"]>;
  marks: NonNullable<RichTextComponents["marks"]>;
  /** The block types a missing component was reported for. */
  warned: Set<string>;
}

export const OxleafContext = createContext<OxleafContextValue | null>(null);

/** The provider's context in the current component, or null. */
export function useOxleafContext(): OxleafContextValue | null {
  return useContext(OxleafContext);
}

/** A provider with a page source of its own: what `OxleafProvider` and the Inertia entry render. */
export function OxleafScope({
  value,
  strings,
  usePageStrings,
  usePageValue = null,
  blocks,
  embedConsent,
  nodes,
  marks,
  children,
}: OxleafProviderProps & {
  usePageValue?: (() => Props | null) | null;
  usePageStrings?: () => SiteStrings | undefined;
}): JSX.Element {
  const [warned] = useState(() => new Set<string>());
  const context = useMemo<OxleafContextValue>(
    () => ({
      value,
      strings,
      usePageStrings,
      usePageValue,
      blocks: blocks ?? {},
      embedConsent,
      nodes: nodes ?? {},
      marks: marks ?? {},
      warned,
    }),
    [value, strings, usePageStrings, usePageValue, blocks, embedConsent, nodes, marks, warned],
  );
  return <OxleafContext value={context}>{children}</OxleafContext>;
}

/**
 * Gives the components and hooks below it the current page's props (`value`) and the site's
 * components: `blocks` by block type handle, and `nodes` and `marks` for rich text.
 */
export function OxleafProvider(props: OxleafProviderProps): JSX.Element {
  return <OxleafScope {...props} />;
}

function useProps(): Props {
  const context = useContext(OxleafContext);
  if (context === null) throw new Error("@oxleaf/react: render inside <OxleafProvider> first");
  const page = context.usePageValue === null ? null : context.usePageValue();
  return page ?? context.value;
}

function hasLeaf(props: Props): props is LeafProps {
  return typeof props === "object" && props !== null && "leaf" in props;
}

/** Get `t(key, args)` for the site of the current render, including SSR and not-found pages. */
export function useStrings(): Translate {
  const context = useContext(OxleafContext);
  if (context === null) throw new Error("@oxleaf/react: render inside <OxleafProvider> first");
  const strings = context.usePageStrings?.() ?? context.strings;
  return (key, args) => translate(strings, key, args);
}

/** The props of the current page; it throws on a page without a leaf, such as the not-found page. */
export function useLeaf<H extends ContentTypeHandle = ContentTypeHandle>(): LeafProps<H> {
  const props = useProps();
  if (!hasLeaf(props)) throw new Error("@oxleaf/react: this page has no leaf");
  return props as unknown as LeafProps<H>;
}

/** The layout leaf registered under `key`, or null when it is not registered or has no leaf. */
export function useLayoutLeaf<H extends ContentTypeHandle = ContentTypeHandle>(
  key: string,
): LeafData<H> | null {
  const layout = useProps()?.layout;
  const entry =
    typeof layout === "object" && layout !== null && Object.hasOwn(layout, key)
      ? layout[key]
      : null;
  return (entry ?? null) as LeafData<H> | null;
}

/** The site of the current page. */
export function useSite(): SiteProps {
  return useProps().site;
}

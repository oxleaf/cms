import { translate, type EmbedConsent, type SiteStrings, type Translate } from "@oxleaf/core";
import type {
  ContentTypeHandle,
  LeafData,
  LeafProps,
  NotFoundProps,
  RichTextMarkType,
  RichTextNodeType,
  SiteProps,
} from "@oxleaf/core";
import {
  computed,
  hasInjectionContext,
  inject,
  isRef,
  type Component,
  type ComputedRef,
  type InjectionKey,
  type Plugin,
  type Ref,
} from "vue";

/** Components that render rich text nodes or marks instead of the default elements. */
export interface RichTextComponents {
  nodes?: Partial<Record<RichTextNodeType, Component>>;
  marks?: Partial<Record<RichTextMarkType, Component>>;
}

/** The options of `createOxleaf`. */
export interface OxleafOptions extends RichTextComponents {
  /** Where the current page's props come from. */
  props: Ref<LeafProps | NotFoundProps> | (() => LeafProps | NotFoundProps);
  /** Resolved interface strings for the current site. */
  strings?: Ref<SiteStrings | undefined> | (() => SiteStrings | undefined);
  /** Block type handle to component. */
  blocks?: Record<string, Component>;
  /** Asked before `OxleafEmbed` loads a provider's player, unless it has a `consent` of its own. */
  embedConsent?: EmbedConsent;
}

/** What the plugin provides to the app's components. */
export interface OxleafContext {
  props: ComputedRef<LeafProps | NotFoundProps>;
  strings: ComputedRef<SiteStrings | undefined>;
  blocks: Record<string, Component>;
  embedConsent: EmbedConsent | undefined;
  nodes: Partial<Record<RichTextNodeType, Component>>;
  marks: Partial<Record<RichTextMarkType, Component>>;
  /** The block types a missing component was reported for. */
  warned: Set<string>;
}

export const OXLEAF: InjectionKey<OxleafContext> = Symbol("oxleaf");

/** Installs the page's props and the site's components for the Oxleaf components and functions. */
export function createOxleaf(options: OxleafOptions): Plugin {
  const source = options.props;
  const strings = options.strings;
  const context: OxleafContext = {
    props: computed(() => (isRef(source) ? source.value : source())),
    strings: computed(() => (isRef(strings) ? strings.value : strings?.())),
    blocks: options.blocks ?? {},
    embedConsent: options.embedConsent,
    nodes: options.nodes ?? {},
    marks: options.marks ?? {},
    warned: new Set(),
  };
  return {
    install(app) {
      app.provide(OXLEAF, context);
    },
  };
}

/** The plugin's context in the current component, or null. */
export function oxleafContext(): OxleafContext | null {
  return hasInjectionContext() ? inject(OXLEAF, null) : null;
}

function required(): OxleafContext {
  const context = oxleafContext();
  if (context === null) throw new Error("@oxleaf/vue: install createOxleaf() first");
  return context;
}

function hasLeaf(props: LeafProps | NotFoundProps): props is LeafProps {
  return typeof props === "object" && props !== null && "leaf" in props;
}

/** The props of the current page; it throws on a page without a leaf, such as the not-found page. */
export function useLeaf<H extends ContentTypeHandle = ContentTypeHandle>(): ComputedRef<
  LeafProps<H>
> {
  const context = required();
  if (!hasLeaf(context.props.value)) throw new Error("@oxleaf/vue: this page has no leaf");
  return context.props as unknown as ComputedRef<LeafProps<H>>;
}

/** The layout leaf registered under `key`, or null when it is not registered or has no leaf. */
export function useLayoutLeaf<H extends ContentTypeHandle = ContentTypeHandle>(
  key: string,
): ComputedRef<LeafData<H> | null> {
  const context = required();
  return computed(() => {
    const layout = context.props.value?.layout;
    const entry =
      typeof layout === "object" && layout !== null && Object.hasOwn(layout, key)
        ? layout[key]
        : null;
    return (entry ?? null) as LeafData<H> | null;
  });
}

/** The site of the current page. */
export function useSite(): ComputedRef<SiteProps> {
  const context = required();
  return computed(() => context.props.value.site);
}

/** Call once during setup. The returned `t(key, args)` follows the current site's locale. */
export function useStrings(): Translate {
  const context = required();
  return (key, args) => translate(context.strings.value, key, args);
}

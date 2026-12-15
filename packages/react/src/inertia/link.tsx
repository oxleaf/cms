import { sanitizeUrl, type LinkValue, type RichTextTreeNode } from "@oxleaf/core";
import { Link } from "@inertiajs/react";
import type { AnchorHTMLAttributes, JSX, ReactNode } from "react";

/** The props of `OxleafLink`; other anchor attributes, such as `className`, go to the link. */
export interface OxleafLinkProps extends Omit<
  AnchorHTMLAttributes<HTMLAnchorElement>,
  "href" | "target" | "rel"
> {
  href?: string | null;
  newTab?: boolean;
  link?: LinkValue | null;
  mark?: RichTextTreeNode;
  children?: ReactNode;
}

interface Target {
  href: string | null;
  newTab: boolean;
  asset?: boolean;
}

function target(props: Pick<OxleafLinkProps, "href" | "newTab" | "link" | "mark">): Target {
  if (props.href !== undefined) return { href: props.href, newTab: props.newTab === true };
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
export function OxleafLink({
  href,
  newTab,
  link,
  mark,
  children,
  ...rest
}: OxleafLinkProps): JSX.Element {
  const resolved = target({ href, newTab, link, mark });
  // Data that never passed `resolve` can hold any `href`.
  const safe = resolved.href === null ? null : sanitizeUrl(resolved.href, "link");
  // Inertia's link takes the same attributes and passes them on to its anchor.
  const attributes = rest as Record<string, unknown>;
  if (safe === null) return <>{children}</>;
  if (isPath(safe) && !resolved.newTab && !resolved.asset) {
    return (
      <Link {...attributes} href={safe}>
        {children}
      </Link>
    );
  }
  return resolved.newTab ? (
    <a {...rest} href={safe} target="_blank" rel="noopener noreferrer">
      {children}
    </a>
  ) : (
    <a {...rest} href={safe}>
      {children}
    </a>
  );
}

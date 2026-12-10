import { clsx } from "clsx";
import type { AnchorHTMLAttributes, ReactNode } from "react";
import { useAdminRouter } from "../app/adminRouter";

/** A link to an admin path, navigated in the app. */
export function Link({
  to,
  children,
  className,
  ...rest
}: { to: string; children: ReactNode } & AnchorHTMLAttributes<HTMLAnchorElement>) {
  const RouterLink = useAdminRouter().Link;
  return (
    <RouterLink
      to={to}
      className={clsx("text-accent underline-offset-2 hover:underline", className)}
      {...rest}
    >
      {children}
    </RouterLink>
  );
}

/** A link that leaves the app (a full document load). */
export function DocumentLink({
  href,
  children,
  className,
  ...rest
}: { href: string; children: ReactNode } & AnchorHTMLAttributes<HTMLAnchorElement>) {
  return (
    <a
      href={href}
      className={clsx("text-accent underline-offset-2 hover:underline", className)}
      {...rest}
    >
      {children}
    </a>
  );
}

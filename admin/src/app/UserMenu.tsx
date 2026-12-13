import { clsx } from "clsx";
import { Settings } from "lucide-react";
import { useContext, useId } from "react";
import { DataContext } from "../data/context";
import { AdminError } from "../data/errors";
import { useSession } from "../data/session";
import { t } from "../i18n";
import { Icon } from "../ui/Icon";
import { VisualText } from "../ui/VisualText";
import { Menu } from "../ui/Menu";
import { useToasts } from "../ui/Toast";
import { useAdminRouter } from "./adminRouter";
import { setFlash } from "./flash";

/** What signing out does once the session ended: a full load of the sign-in screen. */
export interface SignOutTarget {
  assign(url: string): void;
}

/**
 * Signing out: it leaves the screen only once the session has ended (or had already ended:
 * `unauthenticated`); any other failure shows `error.actionFailed` with "Try again" and stays.
 */
export function useSignOut(location: SignOutTarget = window.location): () => Promise<void> {
  const data = useContext(DataContext);
  const toasts = useToasts();
  const signOut = async (): Promise<void> => {
    try {
      await data?.session("sign_out", {});
    } catch (failure) {
      if (!(failure instanceof AdminError && failure.kind === "unauthenticated")) {
        console.error(failure);
        toasts.persistent(t("error.actionFailed"), () => {
          void signOut();
        });
        return;
      }
    }
    setFlash("signedOut");
    location.assign("/admin/login");
  };
  return signOut;
}

/** The initials of a name: the first letters of its first two words, or its first two letters. */
export function initials(name: string): string {
  const words = name
    .trim()
    .split(/\s+/u)
    .filter((word) => word !== "");
  const letters =
    words.length >= 2
      ? `${Array.from(words[0] ?? "")[0] ?? ""}${Array.from(words[1] ?? "")[0] ?? ""}`
      : Array.from(words[0] ?? "")
          .slice(0, 2)
          .join("");
  return letters.toLocaleUpperCase();
}

/**
 * The user menu at the bottom of the sidebar: account settings, the keyboard shortcuts and sign
 * out. Its button shows the user's initials, name and email; collapsed, the initials only.
 * `onShortcuts` opens the shortcuts dialog, which returns focus to the menu's button.
 */
export function UserMenu({
  location = window.location,
  onShortcuts,
  collapsed = false,
}: {
  location?: SignOutTarget;
  onShortcuts?: (opener: () => HTMLElement | null) => void;
  collapsed?: boolean;
}) {
  const session = useSession();
  const router = useAdminRouter();
  const signOut = useSignOut(location);
  const triggerId = useId();
  if (session === null) return null;
  const name = session.user.name;
  return (
    <Menu
      label={t("nav.userMenu", { name })}
      triggerId={triggerId}
      align="start"
      triggerClassName={clsx(
        "flex h-16 w-full items-center gap-2.5 text-left hover:bg-surface-sunken data-popup-open:bg-surface-sunken",
        collapsed ? "justify-center px-0" : "px-4",
      )}
      trigger={
        <>
          <span
            aria-hidden="true"
            className="inline-flex size-7 shrink-0 items-center justify-center rounded-full border border-accent bg-accent-subtle text-xs font-medium text-accent"
          >
            {/* Painted, not text: the button's name is "User menu, {name}" (WCAG 2.5.3). */}
            <VisualText text={initials(name)} />
          </span>
          <span className={clsx("flex min-w-0 flex-1 flex-col", collapsed && "sr-only")}>
            <span className="truncate text-base font-medium text-text">{name}</span>
            <VisualText className="truncate text-xs text-muted" text={session.user.email} />
          </span>
          {collapsed ? null : (
            <span className="text-muted">
              <Icon icon={Settings} name="settings" />
            </span>
          )}
        </>
      }
      items={[
        {
          label: t("nav.account"),
          onSelect: () => {
            void router.navigate("/admin/account");
          },
        },
        ...(onShortcuts === undefined
          ? []
          : [
              {
                label: t("nav.shortcuts"),
                onSelect: () => {
                  onShortcuts(() => document.getElementById(triggerId));
                },
              },
            ]),
        {
          label: t("nav.signOut"),
          onSelect: () => {
            void signOut();
          },
        },
      ]}
    />
  );
}

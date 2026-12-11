import { UserRound } from "lucide-react";
import { useContext } from "react";
import { DataContext } from "../data/context";
import { AdminError } from "../data/errors";
import { useSession } from "../data/session";
import { t } from "../i18n";
import { Icon } from "../ui/Icon";
import { Menu } from "../ui/Menu";
import { useToasts } from "../ui/Toast";
import { useAdminRouter } from "./adminRouter";
import { setFlash } from "./flash";

/** What signing out does once the session ended: a full load of the sign-in screen. */
export interface SignOutTarget {
  assign(url: string): void;
}

/**
 * The user menu of the header: account settings, agent tokens and sign out. Signing out leaves the
 * screen only once the session has ended (or had already ended: `unauthenticated`); any other
 * failure shows `error.actionFailed` with "Try again" and stays (admin-architecture.md 11.1).
 */
export function UserMenu({ location = window.location }: { location?: SignOutTarget }) {
  const session = useSession();
  const router = useAdminRouter();
  const data = useContext(DataContext);
  const toasts = useToasts();
  if (session === null) return null;
  const name = session.user.name;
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
  return (
    <Menu
      label={t("nav.userMenu", { name })}
      trigger={
        <>
          <Icon icon={UserRound} name="user" />
          <span>{name}</span>
        </>
      }
      items={[
        {
          label: t("nav.account"),
          onSelect: () => {
            void router.navigate("/admin/account");
          },
        },
        {
          label: t("nav.tokens"),
          onSelect: () => {
            void router.navigate("/admin/account/tokens");
          },
        },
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

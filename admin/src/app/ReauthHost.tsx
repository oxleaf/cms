import { lazy, Suspense, useState, useSyncExternalStore } from "react";
import { useSession } from "../data/session";
import type { Reauth } from "../state/reauth";

const ReauthDialog = lazy(() => import("../state/ReauthDialog"));

const NEVER = () => () => {};
const CLOSED = () => false;

/** The re-sign-in dialog of the app: its chunk loads the first time a session expires. */
export function ReauthHost({ reauth }: { reauth: Reauth | null }) {
  const session = useSession();
  const open = useSyncExternalStore(
    reauth?.subscribe ?? NEVER,
    reauth === null ? CLOSED : () => reauth.getState().open,
  );
  const [mounted, setMounted] = useState(false);
  if (open && !mounted) setMounted(true);
  if (reauth === null || !mounted) return null;
  return (
    <Suspense fallback={null}>
      <ReauthDialog reauth={reauth} email={session?.user.email ?? ""} />
    </Suspense>
  );
}

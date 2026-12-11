import { RouterProvider, type AnyRouter } from "@tanstack/react-router";
import type { AdminData } from "../data/client";
import { DataContext } from "../data/context";
import { DescriptionContext, EMPTY_DESCRIPTION } from "../data/resources";
import { SchemaContext, type SchemaDescription } from "../data/schema";
import { SessionContext, type SessionStore } from "../data/session";
import { VersionContext, type VersionWatcher } from "../data/version";
import { useLanguage } from "../i18n";
import type { ResourceDescription } from "../resource/types";
import type { Reauth } from "../state/reauth";
import { ToastProvider, ToastRegion } from "../ui/Toast";
import type { AdminRouter } from "./adminRouter";
import { RouterContext } from "./adminRouter";
import { ReauthHost } from "./ReauthHost";
import { Shell, ViewLoaderContext, type LoadView } from "./Shell";

/**
 * The admin: the router, which loads screens, and the shell, which shows them. A language switch
 * renders the whole tree again in the new language, without a reload.
 */
export function App({
  router,
  adapter,
  loadView,
  data,
  session,
  schema = null,
  description = EMPTY_DESCRIPTION,
  reauth = null,
  watcher = null,
}: {
  router: AnyRouter;
  adapter: AdminRouter;
  loadView: LoadView;
  data: AdminData;
  session: SessionStore;
  schema?: SchemaDescription | null;
  /** The resource descriptions of `resource_describe`. */
  description?: ResourceDescription;
  /** The re-sign-in flow of the data client. */
  reauth?: Reauth | null;
  /** The admin-version watcher (2.8). */
  watcher?: VersionWatcher | null;
}) {
  // Reading the language makes a switch render the whole tree again; a component behind `memo`
  // reads it itself (admin-architecture.md 9.5).
  useLanguage();
  return (
    <DataContext.Provider value={data}>
      <SessionContext.Provider value={session}>
        <SchemaContext.Provider value={schema}>
          <DescriptionContext.Provider value={description}>
            <VersionContext.Provider value={watcher}>
              <RouterContext.Provider value={adapter}>
                <ViewLoaderContext.Provider value={loadView}>
                  <ToastProvider>
                    <RouterProvider router={router} />
                    <Shell />
                    <ReauthHost reauth={reauth} />
                    <ToastRegion />
                  </ToastProvider>
                </ViewLoaderContext.Provider>
              </RouterContext.Provider>
            </VersionContext.Provider>
          </DescriptionContext.Provider>
        </SchemaContext.Provider>
      </SessionContext.Provider>
    </DataContext.Provider>
  );
}

import { RouterProvider, type AnyRouter } from "@tanstack/react-router";
import type { AdminData } from "../data/client";
import { DataContext } from "../data/context";
import { SchemaContext, type SchemaDescription } from "../data/schema";
import { SessionContext, type SessionStore } from "../data/session";
import { useLanguage } from "../i18n";
import { ToastProvider, ToastRegion } from "../ui/Toast";
import type { AdminRouter } from "./adminRouter";
import { RouterContext } from "./adminRouter";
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
}: {
  router: AnyRouter;
  adapter: AdminRouter;
  loadView: LoadView;
  data: AdminData;
  session: SessionStore;
  schema?: SchemaDescription | null;
}) {
  // Reading the language makes a switch render the whole tree again.
  useLanguage();
  return (
    <DataContext.Provider value={data}>
      <SessionContext.Provider value={session}>
        <SchemaContext.Provider value={schema}>
          <RouterContext.Provider value={adapter}>
            <ViewLoaderContext.Provider value={loadView}>
              <ToastProvider>
                <RouterProvider router={router} />
                <Shell />
                <ToastRegion />
              </ToastProvider>
            </ViewLoaderContext.Provider>
          </RouterContext.Provider>
        </SchemaContext.Provider>
      </SessionContext.Provider>
    </DataContext.Provider>
  );
}

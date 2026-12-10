import { RouterProvider, type AnyRouter } from "@tanstack/react-router";
import type { AdminData } from "../data/client";
import { DataContext } from "../data/context";
import type { AdminRouter } from "./adminRouter";
import { RouterContext } from "./adminRouter";
import { Shell, ViewLoaderContext, type LoadView } from "./Shell";

/** The admin: the router, which loads screens, and the shell, which shows them. */
export function App({
  router,
  adapter,
  loadView,
  data,
}: {
  router: AnyRouter;
  adapter: AdminRouter;
  loadView: LoadView;
  data: AdminData;
}) {
  return (
    <DataContext.Provider value={data}>
      <RouterContext.Provider value={adapter}>
        <ViewLoaderContext.Provider value={loadView}>
          <RouterProvider router={router} />
          <Shell />
        </ViewLoaderContext.Provider>
      </RouterContext.Provider>
    </DataContext.Provider>
  );
}

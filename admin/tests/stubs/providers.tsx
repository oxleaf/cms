// The providers a form needs around it in a component test: the data client, the schema, the
// router and the toasts.

import type { ReactNode } from "react";
import { RouterContext, type AdminRouter } from "../../src/app/adminRouter";
import type { AdminData } from "../../src/data/client";
import { DataContext } from "../../src/data/context";
import { SchemaContext, type SchemaDescription } from "../../src/data/schema";
import { ToastProvider, ToastRegion } from "../../src/ui/Toast";
import { uxSchema } from "../ux";
import { createDataStub } from "./data";
import { createRouterStub } from "./router";

export function FormProviders({
  data,
  router,
  schema,
  children,
}: {
  data?: AdminData;
  router?: AdminRouter;
  schema?: SchemaDescription;
  children: ReactNode;
}) {
  return (
    <DataContext.Provider value={data ?? createDataStub()}>
      <SchemaContext.Provider value={schema ?? uxSchema}>
        <RouterContext.Provider value={router ?? createRouterStub().router}>
          <ToastProvider>
            {children}
            <ToastRegion />
          </ToastProvider>
        </RouterContext.Provider>
      </SchemaContext.Provider>
    </DataContext.Provider>
  );
}

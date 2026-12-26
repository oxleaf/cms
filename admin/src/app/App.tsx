import { RouterProvider, type AnyRouter } from "@tanstack/react-router";
import { useEffect, useRef, useState } from "react";
import type { AdminData } from "../data/client";
import { DataContext } from "../data/context";
import { DescriptionContext, EMPTY_DESCRIPTION } from "../data/resources";
import { SchemaContext, toSchema, type SchemaDescription } from "../data/schema";
import { SessionContext, type SessionStore } from "../data/session";
import { VersionContext, type VersionWatcher } from "../data/version";
import { afterLanguageSwitch, setExtensionMessages, useLanguage } from "../i18n";
import type { ResourceDescription } from "../resource/types";
import type { Reauth } from "../state/reauth";
import { ToastProvider, ToastRegion } from "../ui/Toast";
import type { AdminRouter } from "./adminRouter";
import { RouterContext } from "./adminRouter";
import { ReauthHost } from "./ReauthHost";
import { SchemaLoadError } from "./SchemaLoadError";
import { Shell, ViewLoaderContext, type LoadView } from "./Shell";

/** Reads `resource_describe` again and applies its messages; `null` when that failed. */
async function describeAgain(data: AdminData): Promise<ResourceDescription | null> {
  const next = (await data
    .read("resource_describe", {})
    .catch(() => null)) as Partial<ResourceDescription> | null;
  if (next?.labels === undefined || next.slots === undefined) return null;
  setExtensionMessages(next.labels.messages);
  return next as ResourceDescription;
}

/**
 * After a language switch: reads `resource_describe` again, whose texts the server resolves in the
 * user's language, and reloads the props of a resource screen and of a leaf edit screen with a slot.
 */
function DescribeAgain({
  data,
  adapter,
  onDescribed,
}: {
  data: AdminData;
  adapter: AdminRouter;
  onDescribed: (description: ResourceDescription) => void;
}) {
  const shown = adapter.useScreen().view;
  const view = useRef(shown);
  useEffect(() => {
    view.current = shown;
  }, [shown]);
  useEffect(
    () =>
      afterLanguageSwitch(async () => {
        const next = await describeAgain(data);
        if (next === null) return;
        onDescribed(next);
        const current = view.current ?? "";
        if (current.startsWith("resource.") || (current === "leaf.edit" && next.slots.length > 0)) {
          await adapter.reload();
        }
      }),
    [data, adapter, onDescribed],
  );
  return null;
}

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
  schema: bootSchema = null,
  schemaFailed = false,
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
  /** Whether `schema_describe` failed at boot; without a session it is never read. */
  schemaFailed?: boolean;
  /** The resource descriptions of `resource_describe`. */
  description?: ResourceDescription;
  /** The re-sign-in flow of the data client. */
  reauth?: Reauth | null;
  /** The admin-version watcher (2.8). */
  watcher?: VersionWatcher | null;
}) {
  // Reading the language makes a switch render the whole tree again; a component behind `memo`
  // reads it itself.
  useLanguage();
  const [described, setDescribed] = useState(description);
  const [schema, setSchema] = useState(bootSchema);
  // What failed at boot is read again together, so the sidebar comes back complete.
  const readSchema = async () => {
    const [next, nextDescribed] = await Promise.all([
      data
        .read("schema_describe", {})
        .then(toSchema)
        .catch(() => null),
      described === EMPTY_DESCRIPTION ? describeAgain(data) : null,
    ]);
    if (nextDescribed !== null) setDescribed(nextDescribed);
    if (next === null) return null;
    return () => {
      setSchema(next);
    };
  };
  return (
    <DataContext.Provider value={data}>
      <SessionContext.Provider value={session}>
        <SchemaContext.Provider value={schema}>
          <DescriptionContext.Provider value={described}>
            <VersionContext.Provider value={watcher}>
              <RouterContext.Provider value={adapter}>
                <ViewLoaderContext.Provider value={loadView}>
                  <ToastProvider>
                    <RouterProvider router={router} />
                    <DescribeAgain data={data} adapter={adapter} onDescribed={setDescribed} />
                    <Shell
                      loadError={
                        schemaFailed && schema === null ? (
                          <SchemaLoadError read={readSchema} />
                        ) : null
                      }
                    />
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

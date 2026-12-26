import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app/App";
import { loadChrome } from "./app/chromeLoader";
import { createAppRouter, createBrowserHistory, createQueryClient } from "./app/router";
import { createViewLoader, DOCUMENT_PAGE } from "./app/views";
import { readBoot } from "./data/boot";
import { createDataClient, type AdminData } from "./data/client";
import { AdminError } from "./data/errors";
import { toSchema, type SchemaDescription } from "./data/schema";
import { createScreenFetcher } from "./data/screens";
import { fetchTransport } from "./data/transport";
import { createSessionStore } from "./data/session";
import { EMPTY_DESCRIPTION } from "./data/resources";
import { createVersionWatcher } from "./data/version";
import { setExtensionMessages, setLanguage } from "./i18n";
import type { ResourceDescription } from "./resource/types";
import { setPollInterval } from "./state/config";
import { createReauth } from "./state/reauth";
import { applyTheme } from "./ui/theme";
import "./ui/theme.css";

const boot = readBoot(document);
// Before the first render: the theme of the setting, and the bundle of the language, so no key is
// ever rendered untranslated.
applyTheme(boot.theme);
await setLanguage(boot.language);

// Local backups of unsaved edits older than seven days go at boot, in a chunk of their own so the
// first screen does not wait for it; this never fails.
void import("./form/backup").then(({ expireBackups }) => expireBackups()).catch(() => undefined);

const watcher = createVersionWatcher(boot.admin_version);
const observe = (version: string | null) => {
  watcher.observe(version);
};
const page = boot.page;
const { router, adapter, afterDispatch } = createAppRouter({
  queryClient: createQueryClient(),
  fetchScreen: createScreenFetcher(fetchTransport, observe),
  watcher,
  location: window.location,
  history: createBrowserHistory(),
  ...(page === undefined
    ? {}
    : page.status === 200
      ? {
          initial: {
            screen: page.screen,
            view: page.view,
            params: page.params,
            query: page.query,
            props: page.props as Record<string, unknown>,
          },
        }
      : {
          initialError: {
            screen: page.screen,
            error: new AdminError(page.error.kind, page.status, page.error.kind),
          },
        }),
});

setPollInterval(boot.poll_interval_ms);
const session = createSessionStore(boot.session);
// The client and the re-sign-in flow need each other: the flow signs in through the client, and
// the client hands it the calls that answered `unauthenticated`.
let data: AdminData | null = null;
const reauth = createReauth({
  signIn: (input) => {
    if (data === null) return Promise.reject(new AdminError("internal", 0, "No data client."));
    return data.session("session_reauth", input);
  },
  onSignedIn: (ctx) => {
    session.set(ctx as Parameters<typeof session.set>[0]);
  },
  location: window.location,
});
const client = createDataClient({
  transport: fetchTransport,
  onVersion: observe,
  afterDispatch,
  reauth,
});
data = client;
// With a session, the schema description is read before the first screen renders: every panel,
// label and column comes from it. When that read fails, `App` shows a load error whose "Try again"
// reads it again. Without a session there is no schema, and the sign-in screens need none. A failed
// `resource_describe` keeps `EMPTY_DESCRIPTION`, which a resource screen shows as a load error
// whose "Try again" reads it again.
let schema: SchemaDescription | null = null;
let schemaFailed = false;
let description = EMPTY_DESCRIPTION;
if (session.get() !== null) {
  // Both descriptions and the chrome's chunk arrive before the first authenticated screen
  // renders, so the navigation never appears after the screen. A chrome chunk that fails to load
  // reloads the page once (`loadChrome`).
  const [schemaOutput, describeOutput] = await Promise.allSettled([
    client.read("schema_describe", {}),
    client.read("resource_describe", {}),
    loadChrome(),
  ]);
  if (schemaOutput.status === "fulfilled") schema = toSchema(schemaOutput.value);
  else schemaFailed = true;
  if (describeOutput.status === "fulfilled") {
    description = describeOutput.value as unknown as ResourceDescription;
    setExtensionMessages(description.labels.messages);
  }
}

const root = document.getElementById("oxleaf-admin");
if (root !== null) {
  createRoot(root).render(
    <StrictMode>
      <App
        router={router}
        adapter={adapter}
        data={client}
        session={session}
        reauth={reauth}
        schema={schema}
        schemaFailed={schemaFailed}
        description={description}
        watcher={watcher}
        loadView={createViewLoader(DOCUMENT_PAGE)}
      />
    </StrictMode>,
  );
}

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app/App";
import { createAppRouter, createBrowserHistory, createQueryClient } from "./app/router";
import { createViewLoader } from "./app/views";
import { readBoot } from "./data/boot";
import { createDataClient } from "./data/client";
import { AdminError } from "./data/errors";
import { createScreenFetcher } from "./data/screens";
import { fetchTransport } from "./data/transport";
import { createSessionStore } from "./data/session";
import { createVersionWatcher } from "./data/version";
import { setLanguage } from "./i18n";
import { applyTheme } from "./ui/theme";
import "./ui/theme.css";

const boot = readBoot(document);
// Before the first render: the theme of the setting, and the bundle of the language, so no key is
// ever rendered untranslated.
applyTheme(boot.theme);
await setLanguage(boot.language);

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

const data = createDataClient({ transport: fetchTransport, onVersion: observe, afterDispatch });
const session = createSessionStore(boot.session);

const root = document.getElementById("oxleaf-admin");
if (root !== null) {
  createRoot(root).render(
    <StrictMode>
      <App
        router={router}
        adapter={adapter}
        data={data}
        session={session}
        loadView={createViewLoader({ storage: window.sessionStorage, location: window.location })}
      />
    </StrictMode>,
  );
}

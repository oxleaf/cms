import { createInertiaApp } from "@inertiajs/vue3";
import createServer from "@inertiajs/vue3/server";
import { oxleafInertia } from "@oxleaf/vue/inertia";
import { createSSRApp, h } from "vue";
import { renderToString } from "vue/server-renderer";

import { blocks } from "./blocks";
import { resolvePage } from "./pages";

createServer((page) =>
  createInertiaApp({
    page,
    render: renderToString,
    serverHead: true,
    resolve: resolvePage,
    setup: ({ App, props, plugin }) =>
      createSSRApp({ render: () => h(App, props) })
        .use(plugin)
        .use(oxleafInertia({ blocks })),
  }),
);

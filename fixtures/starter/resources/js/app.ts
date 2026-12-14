import "../css/app.css";

import { createInertiaApp } from "@inertiajs/vue3";
import { oxleafInertia } from "@oxleaf/vue/inertia";
import { createSSRApp, h } from "vue";

import { blocks } from "./blocks";
import { resolvePage } from "./pages";

void createInertiaApp({
  // The head tags come from the server; the client applies them on every visit.
  serverHead: true,
  progress: { includeCSS: false },
  resolve: resolvePage,
  setup({ el, App, props, plugin }) {
    createSSRApp({ render: () => h(App, props) })
      .use(plugin)
      .use(oxleafInertia({ blocks }))
      .mount(el);
  },
});

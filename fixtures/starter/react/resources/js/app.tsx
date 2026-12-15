import "../css/app.css";

import { createInertiaApp } from "@inertiajs/react";
import { OxleafInertia } from "@oxleaf/react/inertia";
import { createRoot, hydrateRoot } from "react-dom/client";

import { blocks } from "./blocks";
import { resolvePage } from "./pages";

void createInertiaApp({
  serverHead: true,
  progress: { includeCSS: false },
  resolve: resolvePage,
  setup({ el, App, props }) {
    const site = (
      <OxleafInertia initialPage={props.initialPage} blocks={blocks}>
        <App {...props} />
      </OxleafInertia>
    );
    if (el.hasChildNodes()) hydrateRoot(el, site);
    else createRoot(el).render(site);
  },
});

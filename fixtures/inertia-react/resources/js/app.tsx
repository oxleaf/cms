import "../css/app.css";

import { createInertiaApp } from "@inertiajs/react";
import { OxleafInertia } from "@oxleaf/react/inertia";
import { createRoot } from "react-dom/client";

import { blocks } from "./blocks";
import { resolvePage } from "./pages";

void createInertiaApp({
  // The head tags come from the server; the client applies them on every visit.
  serverHead: true,
  resolve: resolvePage,
  setup({ el, App, props }) {
    createRoot(el).render(
      <OxleafInertia initialPage={props.initialPage} blocks={blocks}>
        <App {...props} />
      </OxleafInertia>,
    );
  },
});

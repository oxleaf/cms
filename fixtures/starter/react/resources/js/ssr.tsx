import { createInertiaApp } from "@inertiajs/react";
import createServer from "@inertiajs/react/server";
import { OxleafInertia } from "@oxleaf/react/inertia";
import { renderToString } from "react-dom/server";

import { blocks } from "./blocks";
import { resolvePage } from "./pages";

createServer((page) =>
  createInertiaApp({
    page,
    render: renderToString,
    serverHead: true,
    resolve: resolvePage,
    setup: ({ App, props }) => (
      <OxleafInertia initialPage={props.initialPage} blocks={blocks}>
        <App {...props} />
      </OxleafInertia>
    ),
  }),
);

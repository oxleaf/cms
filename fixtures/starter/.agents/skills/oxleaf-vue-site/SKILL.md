---
name: oxleaf-vue-site
description: Render Oxleaf pages, blocks, links and images in Vue, change layouts or live preview, localize site interface text, or edit shared Inertia props and forms.
---

# Oxleaf Vue site

## Render a page or block

1. Read the model in `resources/js/types/oxleaf.d.ts`. For a missing type or field, use `oxleaf-content` to change the model and regenerate declarations.
2. Match the page name in `resources/js/pages/` to the content type in PascalCase. Read typed fields with `useLeaf<"article">()` and pass alternates to `SiteLayout.vue`. Get the menu and settings with `useLayoutLeaf`. The server supplies head tags for both SSR and Inertia navigation.
3. Match each block handle to a component in `resources/js/blocks.ts`. Keep one root element per block so the preview receives `data-oxleaf-uid` and `data-oxleaf-block`. Render nested blocks with `OxleafBlocks`, rich text with `RichText` and the starter’s `rich-text` class, and image transforms with `OxleafImage`.
4. Use `OxleafLink` from `@oxleaf/vue/inertia` with the resolved link. Check that internal visits use Inertia and that fragments, downloads and new tabs follow the link's intent.

Oxleaf stores times in UTC, and editors enter them in the time zone of their browser. `formatDate` in `resources/js/date.ts` shows the UTC date. For a time of day, such as the start of an event, write a formatter with the time zone the visitors expect.

## Shared props and forms

Oxleaf pages and 404s run without a session. In `HandleInertiaRequests::share`, read optional values with `request.session().ok()` as the starter does. Use explicit `web` routes for signed-in pages and form redirects that need flash messages or validation errors. After changing shared props, check both a published page and a missing URL. Expect 200 and 404 without a session cookie.

## Translate interface text

Add each semantic key with `text` and `description` in `resources/strings/en.json`. Supply translations in the other registered locale files. Register new catalogues in `src/oxleaf.rs`. In setup, call `const t = useStrings()` and render with `t("category.empty")`. Run `cargo run -- oxleaf:strings:check` and resolve missing keys for every affected locale.

## Verify

Run `npm run typecheck`, `npm run test` and `npm run build:ssr`. The HTML holds the rendered page only with SSR, which `.env` leaves off. Set `INERTIA_SSR=true`, run `node bootstrap/ssr/app.js` beside the app and stop it afterwards. Inspect the initial HTML for the page heading, blocks and navigation, then verify the affected route after an Inertia visit. For block changes, select the block in live preview and confirm the matching element is highlighted.

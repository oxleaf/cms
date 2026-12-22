import { expect, test, vi } from "vitest";
import type { EmbedValue } from "@oxleaf/core";
import { embedCases, headCases, propsCases, richTextCases } from "./fixtures/vectors.ts";
import { PAGE_ID, imageAsset, pageProps, withPreview } from "./fixtures/props.ts";

test("AC-CORE-08 the entry and its functions run in Node without DOM globals", async () => {
  expect(typeof window).toBe("undefined");
  expect(typeof document).toBe("undefined");
  const core = await import("@oxleaf/core");
  const props = propsCases[0]!;
  const rich = richTextCases[0]!;
  const head = headCases[0]!;
  const apply = vi.fn();

  expect(() => {
    core.toRichTextTree(rich.resolved);
    core.mapFields(props.plan, props.fields, props.refs);
    const base = withPreview(pageProps, PAGE_ID);
    core.applyPreviewUpdate(
      { ...base, preview: { ...base.preview!, plan: props.plan } },
      { fields: props.fields, refs: props.refs },
    );
    core.deriveSeo(head.input);
    core.imageMarkup(imageAsset, { transform: "card" });
    core.embedMarkup(embedCases[0]!.embed as EmbedValue);
    core.createPreviewBridge({ getProps: () => base, apply }).start();
  }).not.toThrow();
  expect(apply).not.toHaveBeenCalled();
});

test("AC-CORE-09 the entry exports exactly the declared values", async () => {
  const core = await import("@oxleaf/core");

  expect(Object.keys(core).sort()).toEqual(
    [
      "PREVIEW_SOURCE",
      "PREVIEW_VERSION",
      "mapFields",
      "resolveRichText",
      "toRichTextTree",
      "applyPreviewUpdate",
      "deriveSeo",
      "sanitizeUrl",
      "blockAttrs",
      "imageMarkup",
      "embedMarkup",
      "isPreviewMessage",
      "createPreviewBridge",
      "routeHref",
      "translate",
    ].sort(),
  );
});

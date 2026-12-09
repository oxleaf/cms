import { expect, test } from "vitest";
import { isPreviewMessage } from "@oxleaf/core";

test("AC-PVW-40 isPreviewMessage accepts the three shapes and nothing else", () => {
  const envelope = { source: "oxleaf", version: 1 };
  const readyMessage = { ...envelope, type: "preview:ready", leafId: "l", site: "demo-en" };
  const update = {
    ...envelope,
    type: "preview:update",
    leafId: "l",
    site: "demo-en",
    seq: 1,
    props: { fields: {}, refs: { leaves: {}, assets: {} } },
  };
  const renderedMessage = { ...envelope, type: "preview:rendered", seq: 1 };

  for (const shape of [readyMessage, update, renderedMessage])
    expect(isPreviewMessage(shape)).toBe(true);

  const { site: _site, ...readyWithoutSite } = readyMessage;
  for (const variant of [
    { ...update, version: 2 },
    { ...update, source: "x" },
    { ...update, type: "preview:other" },
    { ...update, props: { fields: {}, refs: { leaves: {} } } },
    { ...update, seq: 0 },
    readyWithoutSite,
    null,
    "preview:ready",
  ]) {
    expect(isPreviewMessage(variant), JSON.stringify(variant)).toBe(false);
  }
});

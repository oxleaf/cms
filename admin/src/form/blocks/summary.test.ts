import { beforeAll, expect, test } from "vitest";
import { setMessages } from "../../i18n";
import english from "../../i18n/locales/en.json";
import { id, uxDocument, uxSchema } from "../../../tests/ux";
import { createRefStore } from "../refs";
import type { StoredBlock } from "../types";
import { blockSummary } from "./summary";

beforeAll(() => {
  setMessages("en", english);
});

test("AC-AFORM-13 a block's summary is its first text depth-first, else its first asset's filename", () => {
  const blocks = uxDocument("leaf.about@demo-en").fields["blocks"] as StoredBlock[];
  const refs = createRefStore({ assets: { [id("asset.teamAda")]: { filename: "ada.jpg" } } });
  expect(blocks.map((block) => blockSummary(block, uxSchema, refs))).toEqual([
    "About Oxleaf",
    "We are a small team building a fast CMS.",
    "Column one",
    "Fast to run, fast to ship.",
    "Contact us",
  ]);
  const columns = blocks.find((block) => block["_uid"] === id("uid.aboutColumns"))?.[
    "columns"
  ] as StoredBlock[];
  const second = columns[1]?.["content"] as StoredBlock[];
  const image = second.find((block) => block["_uid"] === id("uid.aboutColumn2Image"));
  if (image === undefined) throw new Error("image");
  expect(blockSummary(image, uxSchema, refs)).toBe("ada.jpg");
});

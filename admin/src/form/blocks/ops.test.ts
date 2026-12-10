import { beforeEach, expect, test } from "vitest";
import { blockOf, groupOf, type FieldDescription } from "../../data/schema";
import { id, leafForm, uxSchema } from "../../../tests/ux";
import type { StoredBlock, StoredItem } from "../types";
import { canPaste, CLIPBOARD_KEY, copyBlock, pasteBlock } from "./clipboard";
import { cloneWithNewUids, insertAt, moveTo, newBlock, newItem, removeByUid } from "./ops";

const V4 = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

beforeEach(() => {
  localStorage.clear();
});

function uids(value: unknown, into: string[] = []): string[] {
  if (Array.isArray(value)) for (const item of value) uids(item, into);
  else if (typeof value === "object" && value !== null) {
    const record = value as Record<string, unknown>;
    if (typeof record["_uid"] === "string") into.push(record["_uid"]);
    for (const child of Object.values(record)) uids(child, into);
  }
  return into;
}

function withoutUids(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(withoutUids);
  if (typeof value !== "object" || value === null) return value;
  return Object.fromEntries(
    Object.entries(value)
      .filter(([key]) => key !== "_uid")
      .map(([key, child]) => [key, withoutUids(child)]),
  );
}

test("AC-AFORM-06 a new block gets a version 4 _uid and the defaults of its type", () => {
  const form = leafForm("leaf.about@demo-en");
  const before = form.getValue("fields.blocks") as StoredBlock[];
  const quote = blockOf(uxSchema, "quote");
  if (quote === null) throw new Error("quote");
  form.pushItem("fields.blocks", newBlock(quote));

  const after = form.getValue("fields.blocks") as StoredBlock[];
  expect(after).toHaveLength(6);
  const added = after[5] as StoredBlock;
  expect(added["_type"]).toBe("quote");
  expect(added["_uid"]).toMatch(V4);
  expect(before.map((block) => block["_uid"])).not.toContain(added["_uid"]);
  for (const field of quote.fields) expect(added[field.handle]).toEqual(field.default);
  for (let index = 0; index < 5; index += 1) expect(after[index]).toBe(before[index]);
  form.destroy();
});

test("AC-AFORM-07 a duplicate sits below the original with new _uids throughout", () => {
  const form = leafForm("leaf.about@demo-en");
  const blocks = form.getValue("fields.blocks") as StoredBlock[];
  const index = blocks.findIndex((block) => block["_uid"] === id("uid.aboutColumns"));
  expect(index).toBe(2);
  const original = blocks[index] as StoredBlock;
  const before = new Set(uids(form.values.fields));
  form.setValue("fields.blocks", insertAt(blocks, cloneWithNewUids(original), index + 1));

  const after = form.getValue("fields.blocks") as StoredBlock[];
  const copy = after[3] as StoredBlock;
  const all = uids(form.values.fields);
  expect(new Set(all).size).toBe(before.size + 6);
  expect(all.length).toBe(new Set(all).size);
  expect(withoutUids(copy)).toEqual(withoutUids(original));
  expect(after[2]).toBe(original);
  form.destroy();
});

test("AC-AFORM-08 move, remove and undo keep the _uids", () => {
  const form = leafForm("leaf.about@demo-en");
  const types = () =>
    (form.getValue("fields.blocks") as StoredBlock[]).map((block) => block["_type"]);
  form.setValue(
    "fields.blocks",
    moveTo(form.getValue("fields.blocks") as StoredBlock[], id("uid.aboutQuote"), 1),
  );
  expect(types()).toEqual(["hero", "quote", "text", "columns", "cta"]);
  const removed = removeByUid(form.getValue("fields.blocks") as StoredBlock[], id("uid.aboutText"));
  form.setValue("fields.blocks", removed.list);
  expect(types()).toHaveLength(4);
  form.setValue(
    "fields.blocks",
    insertAt(form.getValue("fields.blocks") as StoredBlock[], removed.removed, removed.index),
  );
  expect(types()).toEqual(["hero", "quote", "text", "columns", "cta"]);
  expect((form.getValue("fields.blocks") as StoredBlock[])[2]?.["_uid"]).toBe(id("uid.aboutText"));
  form.destroy();
});

test("AC-AFORM-09 Copy and Paste block move a block between leaves with a new _uid", () => {
  const about = leafForm("leaf.about@demo-en");
  const services = leafForm("leaf.services@demo-en");
  const quote = (about.getValue("fields.blocks") as StoredBlock[]).find(
    (block) => block["_uid"] === id("uid.aboutQuote"),
  );
  if (quote === undefined) throw new Error("quote");
  copyBlock(quote);
  const stored = JSON.parse(localStorage.getItem(CLIPBOARD_KEY) ?? "null") as { type: string };
  expect(stored.type).toBe("quote");

  const pasted = pasteBlock();
  if (pasted === null) throw new Error("nothing pasted");
  services.pushItem("fields.blocks", pasted);
  const last = (services.getValue("fields.blocks") as StoredBlock[]).at(-1) as StoredBlock;
  expect(last["_type"]).toBe("quote");
  expect(last["quote"]).toBe("Fast to run, fast to ship.");
  expect(last["_uid"]).not.toBe(id("uid.aboutQuote"));

  const column = blockOf(uxSchema, "column");
  const content = column?.fields.find((field: FieldDescription) => field.handle === "content");
  if (content === undefined) throw new Error("content");
  const columns = (about.getValue("fields.blocks") as StoredBlock[]).find(
    (block) => block["_uid"] === id("uid.aboutColumns"),
  )?.["columns"] as StoredBlock[];
  const first = columns[0]?.["content"] as unknown[];
  expect(canPaste(content, first.length)).toBe(false);
  about.destroy();
  services.destroy();
});

test("AC-AFORM-10 a new list item has a version 4 _uid and no _type", () => {
  const form = leafForm("leaf.mainMenu@demo-en");
  const group = groupOf(uxSchema, "menu-item");
  if (group === null) throw new Error("menu-item");
  form.pushItem("fields.items", newItem(group));
  const items = form.getValue("fields.items") as StoredItem[];
  expect(items).toHaveLength(5);
  expect(items[4]?.["_uid"]).toMatch(V4);
  expect(items[4]).not.toHaveProperty("_type");
  form.destroy();
});

import { expectTypeOf, test } from "vitest";
import type { BlockOf, LeafMeta, LeafProps, LeafRef, RefFields } from "@oxleaf/core";
import "./fixtures/register.js";

test("AC-CORE-21 the Register augmentation types the props", () => {
  expectTypeOf<LeafProps<"article">["fields"]["title"]>().toEqualTypeOf<string>();
  expectTypeOf<
    LeafProps<"article">["fields"]["category"]
  >().toEqualTypeOf<LeafRef<"category"> | null>();
  expectTypeOf<BlockOf<"quote">["_type"]>().toEqualTypeOf<"quote">();
  expectTypeOf<"summary">().toExtend<keyof RefFields<"article">>();
  expectTypeOf<"body">().not.toExtend<keyof RefFields<"article">>();
  expectTypeOf<LeafMeta<"article">["content_type"]>().toEqualTypeOf<"article">();
});

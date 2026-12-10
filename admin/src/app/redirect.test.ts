import { expect, test } from "vitest";
import { signInTarget } from "./redirect";

test("AC-ADATA-36 only admin paths are sign-in targets", () => {
  expect(signInTarget("/admin/sites/demo-en/leaves/x?tab=seo")).toBe(
    "/admin/sites/demo-en/leaves/x?tab=seo",
  );
  expect(signInTarget("/admin")).toBe("/admin");
  for (const unsafe of [
    "//evil.test/admin/",
    "https://evil.test/admin/",
    "/administrator",
    "/admin/a\\b",
    "",
  ]) {
    expect(signInTarget(unsafe), unsafe).toBe("/admin");
  }
});

import { expect, test } from "vitest";
import { screenErrorView } from "./errors";

test("AC-ADATA-39 a failed screen load shows the view of its error kind", () => {
  expect(screenErrorView("permission_denied")).toBe("denied");
  expect(screenErrorView("not_found")).toBe("not_found");
  expect(screenErrorView("trashed")).toBe("not_found");
  expect(screenErrorView("not_allowed_here")).toBe("not_allowed");
  for (const kind of [
    "invalid_input",
    "rate_limited",
    "unavailable",
    "internal",
    "network",
  ] as const) {
    expect(screenErrorView(kind), kind).toBe("load");
  }
});

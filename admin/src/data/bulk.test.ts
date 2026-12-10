import { expect, test } from "vitest";
import { createDataStub } from "../../tests/stubs/data";
import { runBulk } from "./bulk";
import { AdminError } from "./errors";

test("AC-ADATA-38 a bulk publish dispatches one action per row, one at a time, in row order", async () => {
  let inFlight = 0;
  let most = 0;
  let calls = 0;
  const data = createDataStub({
    leaf_publish: async () => {
      calls += 1;
      const call = calls;
      inFlight += 1;
      most = Math.max(most, inFlight);
      await new Promise((resolve) => setTimeout(resolve, 0));
      inFlight -= 1;
      if (call === 2) throw new AdminError("validation_failed", 422, "problems", { problems: [] });
      return { version: call };
    },
  });
  const rows = ["row-1", "row-2", "row-3"];

  const result = await runBulk(rows, (leaf) =>
    data.dispatch("leaf_publish", { leaf, site: "demo-en" } as never),
  );

  expect(data.calls.map((call) => (call.input as { leaf: string }).leaf)).toEqual(rows);
  expect(most).toBe(1);
  expect(result.succeeded).toHaveLength(2);
  expect(result.failed).toHaveLength(1);
  expect(result.failed[0]?.item).toBe("row-2");
});

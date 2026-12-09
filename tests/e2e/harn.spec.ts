import { actions, agent, expect, ids, test } from "./fixture.ts";

test("AC-HARN-53 a page fetched without JavaScript was rendered by the SSR sidecar", async ({
  request,
  staticHtml,
}) => {
  const response = await request.get("/about");

  expect(response.status()).toBe(200);
  const page = await staticHtml(await response.text());
  await expect(page.locator("h1")).toHaveText("About us");
});

test("AC-HARN-54 an agent with an unknown token is refused and writes nothing", async ({
  request,
  baseURL,
}) => {
  const result = await agent("oxl_" + "A".repeat(43), baseURL ?? "").call("UpdateLeaf", {
    leaf: ids["leaf.contact"],
    site: "demo-en",
    base_version: 1,
    fields: { title: "X" },
  });

  expect(result.status).toBe(401);
  expect(await actions(request)).toEqual([]);
});

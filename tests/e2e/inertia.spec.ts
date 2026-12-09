import { expect, test } from "./fixture.ts";

test("AC-INERTIA-22 an article rendered on the server carries its fields and its head", async ({
  page,
  staticHtml,
}) => {
  const response = await page.request.get("/news/hello-oxleaf");

  expect(response.status()).toBe(200);
  const html = await staticHtml(await response.text());
  await expect(html.locator("h1")).toHaveText("Hello Oxleaf");
  await expect(html.locator('[data-oxleaf-field="summary"]')).toHaveText("Our first article.");
  await expect(html.locator('[data-oxleaf-field="body"] p')).toHaveText("Welcome to Oxleaf.");
  await expect(html).toHaveTitle("Hello Oxleaf");
});

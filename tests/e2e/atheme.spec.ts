import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { expect, test } from "./fixture.ts";

function brandFile(name: string): Buffer {
  return readFileSync(fileURLToPath(new URL(`../../docs/brand/${name}`, import.meta.url)));
}

test("AC-ATHEME-10 the sign-in logo follows the colour scheme", async ({ browser, baseURL }) => {
  for (const [scheme, shown, file] of [
    ["light", "logo-light", "oxleaf-logo.svg"],
    ["dark", "logo-dark", "oxleaf-logo-dark.svg"],
  ] as const) {
    const context = await browser.newContext({ baseURL: baseURL ?? "", colorScheme: scheme });
    try {
      const page = await context.newPage();
      const responses = new Map<string, Buffer>();
      page.on("response", (response) => {
        if (response.url().endsWith(".svg")) {
          void response.body().then(
            (body) => responses.set(new URL(response.url()).pathname, body),
            () => {},
          );
        }
      });
      await page.goto("/admin/login");
      await expect(page.getByRole("heading", { level: 1 })).toHaveText("Sign in to Oxleaf");

      const logos = page.locator("main img[data-brand]");
      await expect(logos).toHaveCount(2);
      const visible = [];
      for (const logo of await logos.all()) {
        const display = await logo.evaluate((element) => getComputedStyle(element).display);
        if (display !== "none") visible.push(logo);
      }
      expect(visible, scheme).toHaveLength(1);
      const logo = visible[0];
      if (logo === undefined) throw new Error("no visible logo");
      await expect(logo).toHaveAttribute("data-brand", shown);
      await expect(logo).toHaveAttribute("alt", "");
      const box = await logo.boundingBox();
      expect(box?.height, scheme).toBe(40);
      const src = new URL((await logo.getAttribute("src")) ?? "", page.url()).pathname;
      await expect.poll(() => responses.has(src)).toBe(true);
      expect(responses.get(src)?.equals(brandFile(file)), `${src} is ${file}`).toBe(true);
    } finally {
      await context.close();
    }
  }
});

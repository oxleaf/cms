// @vitest-environment jsdom
import { expect, test, vi } from "vitest";
import { renderToString } from "vue/server-renderer";
import { ssrApp } from "./fixtures/ssr-app.ts";

test("AC-VUE-10 the server's HTML hydrates without a mismatch", async () => {
  const html = await renderToString(ssrApp());
  const container = document.createElement("div");
  container.innerHTML = html;
  document.body.append(container);
  const warn = vi.spyOn(console, "warn");
  const error = vi.spyOn(console, "error");

  const app = ssrApp();
  app.mount(container);

  expect(warn).not.toHaveBeenCalled();
  expect(error).not.toHaveBeenCalled();
  expect(container.innerHTML).toBe(html);
  app.unmount();
});

import { act, render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { loadLocale, localeImporters, setLanguage, t, useLanguage } from "./index";

function Assets() {
  useLanguage();
  return <p>{t("nav.assets")}</p>;
}

test("AC-AI18N-12 a language switch loads the other bundle once and renders again without a reload", async () => {
  const en = vi.spyOn(localeImporters, "en");
  const nl = vi.spyOn(localeImporters, "nl");
  // A reload would start a fresh window without this marker.
  const marker = Symbol("no reload");
  (window as unknown as Record<string, unknown>)["oxleafNoReload"] = marker;

  await loadLocale("en");
  render(<Assets />);
  expect(screen.getByText("Assets")).toBeDefined();
  expect(en).toHaveBeenCalledTimes(1);
  expect(nl).not.toHaveBeenCalled();

  await act(async () => {
    await setLanguage("nl");
  });

  expect(nl).toHaveBeenCalledTimes(1);
  expect(en).toHaveBeenCalledTimes(1);
  expect(document.documentElement.lang).toBe("nl");
  expect(t("leaf.save")).toBe("Opslaan");
  expect(await screen.findByText("Bestanden")).toBeDefined();
  expect(screen.queryByText("Assets")).toBeNull();
  expect((window as unknown as Record<string, unknown>)["oxleafNoReload"]).toBe(marker);
});

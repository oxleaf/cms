import { render } from "@testing-library/react";
import { beforeAll, expect, test } from "vitest";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { StatusBadge, type Status } from "./StatusBadge";

beforeAll(() => {
  setMessages("en", english);
});

const STATUSES: readonly [Status, string][] = [
  ["draft", "Draft"],
  ["published", "Published"],
  ["changed", "Changed"],
  ["scheduled", "Scheduled"],
  ["disabled", "Disabled"],
];

test("AC-ATHEME-08 a status badge carries its text, an icon of its own shape and only its own colour", () => {
  const icons: string[] = [];
  for (const [status, text] of STATUSES) {
    const { container, unmount } = render(<StatusBadge status={status} />);
    const badge = container.firstElementChild as HTMLElement;
    expect(badge.textContent, status).toBe(text);
    const iconElements = badge.querySelectorAll("[data-icon]");
    expect(iconElements.length, status).toBe(1);
    icons.push(iconElements[0]?.getAttribute("data-icon") ?? "");
    const classes = [...badge.classList];
    expect(classes, status).toContain(`text-status-${status}`);
    for (const [other] of STATUSES) {
      if (other === status) continue;
      expect(
        classes.some((name) => name.includes(`status-${other}`)),
        `${status} has the colour of ${other}`,
      ).toBe(false);
    }
    unmount();
  }
  expect(new Set(icons).size).toBe(5);
});

test("a status badge with a text id shows its text in the element of that id, once", () => {
  const { container } = render(<StatusBadge status="draft" textId="row-status" />);
  const text = document.getElementById("row-status");
  expect(text?.textContent).toBe("Draft");
  // A widget described by this element describes it with the words on screen, not with a
  // visually hidden copy of words that CSS paints.
  expect(text?.classList.contains("sr-only")).toBe(false);
  expect(container.firstElementChild?.textContent).toBe("Draft");
});

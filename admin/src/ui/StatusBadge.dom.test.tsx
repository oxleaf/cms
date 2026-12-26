import { render } from "@testing-library/react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { setMessages } from "../i18n";
import english from "../i18n/locales/en.json";
import { StatusBadge, type Status } from "./StatusBadge";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  vi.useRealTimers();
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

/** What a badge with a date shows, and what it tells assistive technology and the tooltip. */
function dated(date: string | null, status: Status = "scheduled") {
  const { container, unmount } = render(<StatusBadge status={status} scheduledFor={date} />);
  const element = container.firstElementChild as HTMLElement;
  const seen = {
    shown: element.querySelector('[aria-hidden="true"]:not(svg)')?.textContent,
    spoken: element.querySelector(".sr-only")?.textContent,
    tooltip: element.title,
    text: element.textContent,
  };
  unmount();
  return seen;
}

test("AC-LIST-19 a scheduled badge shows its date and keeps the word and the full date", () => {
  vi.useFakeTimers({ now: new Date("2026-12-01T12:00:00Z"), toFake: ["Date"] });
  const now = dated("2026-12-28T12:00:00");
  expect(now.shown).toBe("28 Dec, 12:00");
  expect(now.spoken).toBe("Scheduled · 28 Dec 2026, 12:00");
  expect(now.tooltip).toBe("Scheduled · 28 Dec 2026, 12:00");
  // Another year than this one shows.
  expect(dated("2027-01-02T12:00:00").shown).toBe("2 Jan 2027, 12:00");
  // Without a date, and for another status that has one, the word stands.
  expect(dated(null).text).toBe("Scheduled");
  expect(dated("2026-12-28T12:00:00", "published").text).toBe("Published");
});

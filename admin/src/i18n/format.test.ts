import { afterEach, expect, test } from "vitest";
import {
  formatDate,
  formatDateTime,
  formatDimensions,
  formatFileSize,
  formatNumber,
  formatTime,
  wholeDaysUntil,
} from "./format";
import { setMessages } from "./index";
import english from "./locales/en.json";
import dutch from "./locales/nl.json";

afterEach(() => {
  setMessages("en", english);
});

test("AC-AI18N-09 dates and times follow the admin language", () => {
  setMessages("en", english);
  expect(formatDateTime("2026-12-08T09:00:00Z", "Europe/Amsterdam")).toBe("8 Dec 2026, 10:00");
  expect(formatDate("2026-12-08T09:00:00Z", "Europe/Amsterdam")).toBe("8 Dec 2026");
  expect(formatTime("2026-12-01T12:00:00Z", "Europe/Amsterdam")).toBe("13:00");
  setMessages("nl", dutch);
  expect(formatDateTime("2026-12-08T09:00:00Z", "Europe/Amsterdam")).toBe("8 dec 2026, 10:00");
  expect(formatDate("2026-12-08T09:00:00Z", "Europe/Amsterdam")).toBe("8 dec 2026");
  expect(formatTime("2026-12-01T12:00:00Z", "Europe/Amsterdam")).toBe("13:00");
});

test("AC-AI18N-10 numbers, sizes, dimensions and whole days", () => {
  setMessages("en", english);
  expect([
    formatNumber(1234),
    formatFileSize(421888),
    formatFileSize(1258291),
    formatDimensions(2400, 1600),
  ]).toEqual(["1,234", "412 KB", "1.2 MB", "2400 × 1600"]);
  setMessages("nl", dutch);
  expect([
    formatNumber(1234),
    formatFileSize(421888),
    formatFileSize(1258291),
    formatDimensions(2400, 1600),
  ]).toEqual(["1.234", "412 KB", "1,2 MB", "2400 × 1600"]);
  expect(wholeDaysUntil("2026-12-26T12:00:00Z", "2026-12-20T12:00:01Z")).toBe(5);
  expect(wholeDaysUntil("2026-12-01T00:00:00Z", "2026-12-20T00:00:00Z")).toBe(0);
});

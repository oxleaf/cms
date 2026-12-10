// The admin's translations: `t()` over the bundle of the active language. The two bundles are
// separate chunks; only the active one is loaded.

import { IntlMessageFormat } from "intl-messageformat";
import type english from "./locales/en.json";

/** Every key of the English bundle. */
export type MessageKey = keyof typeof english;
export type Language = "en" | "nl";
type Messages = Readonly<Record<MessageKey, string>>;

let language: Language = "en";
let messages: Messages | null = null;
const formats = new Map<string, IntlMessageFormat>();

/** Makes `bundle` the active bundle. */
export function setMessages(lang: Language, bundle: Messages): void {
  language = lang;
  messages = bundle;
  formats.clear();
}

/** Loads the bundle of `lang` and makes it active. */
export async function loadLocale(lang: Language): Promise<void> {
  const module =
    lang === "nl" ? await import("./locales/nl.json") : await import("./locales/en.json");
  setMessages(lang, module.default);
}

/** The active language. */
export function currentLanguage(): Language {
  return language;
}

/** The text of `key` in the active language, with `values` filled in. */
export function t(key: MessageKey, values?: Readonly<Record<string, string | number>>): string {
  const source = messages?.[key] ?? key;
  let format = formats.get(key);
  if (format === undefined) {
    format = new IntlMessageFormat(source, language);
    formats.set(key, format);
  }
  return String(format.format(values));
}

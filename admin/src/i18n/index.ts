// The admin's translations: the only way to get text. The two bundles are separate chunks; only the
// active one is loaded, the other on a language switch.

import { IntlMessageFormat } from "intl-messageformat";
import { useSyncExternalStore } from "react";
import type english from "./locales/en.json";

/** Every key of the English bundle. */
export type MessageKey = keyof typeof english;
export type Language = "en" | "nl";
export type Messages = Readonly<Record<MessageKey, string>>;
export type MessageArgs = Readonly<Record<string, string | number | Date>>;

type LocaleModule = { default: Messages };

/** How each bundle is loaded: a dynamic import, so each is a chunk of its own. */
export const localeImporters: Record<Language, () => Promise<LocaleModule>> = {
  en: () => import("./locales/en.json"),
  nl: () => import("./locales/nl.json"),
};

let language: Language = "en";
let messages: Messages | null = null;
const loaded = new Map<Language, Messages>();
const formats = new Map<string, IntlMessageFormat>();
const listeners = new Set<() => void>();

function notify(): void {
  for (const listener of listeners) listener();
}

/** Makes `bundle` the active bundle of `lang`. */
export function setMessages(lang: Language, bundle: Messages): void {
  language = lang;
  messages = bundle;
  loaded.set(lang, bundle);
  formats.clear();
  notify();
}

/** Loads the bundle of `lang`, once, and makes it active. */
export async function loadLocale(lang: Language): Promise<void> {
  let bundle = loaded.get(lang);
  if (bundle === undefined) {
    bundle = (await localeImporters[lang]()).default;
  }
  setMessages(lang, bundle);
}

const switches = new Set<() => Promise<void>>();

/** Runs `hook` after every later `setLanguage`, which waits for it; returns its removal. */
export function afterLanguageSwitch(hook: () => Promise<void>): () => void {
  switches.add(hook);
  return () => {
    switches.delete(hook);
  };
}

/**
 * Applies a language without a reload: loads its chunk, swaps the bundle, sets `<html lang>`, then
 * runs the hooks of `afterLanguageSwitch` (the texts the server resolves in the language).
 */
export async function setLanguage(lang: Language): Promise<void> {
  await loadLocale(lang);
  if (typeof document !== "undefined") document.documentElement.lang = lang;
  await Promise.all([...switches].map((hook) => hook()));
}

/** The active language. */
export function currentLanguage(): Language {
  return language;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * The active language; a component that calls it renders again when the language changes. `App`
 * calls it for the whole tree, and every component wrapped in `memo` calls it itself
 * (admin-architecture.md 9.5).
 */
export function useLanguage(): Language {
  return useSyncExternalStore(subscribe, currentLanguage, currentLanguage);
}

/**
 * The keys whose arguments embed a schema label mid-sentence, with the arguments `inlineLabel`
 * applies to.
 */
const INLINE_ARGS: Readonly<Partial<Record<string, readonly string[]>>> = {
  "list.add": ["type"],
  "leaf.create.title": ["type"],
  "list.empty": ["plural"],
  "list.filteredEmpty": ["plural"],
  "list.filterAll": ["plural"],
  "relation.choose": ["label"],
  "relation.add": ["label"],
  "relation.createNew": ["type"],
  "blocks.addType": ["label"],
  "blocks.min": ["plural"],
  "resource.conflict.title": ["type"],
  "resource.slot.count": ["singular", "plural"],
};

/**
 * A schema label as it reads mid-sentence: unchanged when the message starts with the argument or
 * the label's second character is upper case ("SEO", "OG image"); otherwise with its first
 * character lower-cased.
 */
export function inlineLabel(label: string, message: string, arg: string): string {
  if (message.startsWith(`{${arg}}`)) return label;
  const second = label.charAt(1);
  if (second !== "" && second === second.toUpperCase() && second !== second.toLowerCase()) {
    return label;
  }
  return label.charAt(0).toLowerCase() + label.slice(1);
}

function formatted(key: string, source: string, args?: MessageArgs): string {
  let format = formats.get(key);
  if (format === undefined) {
    format = new IntlMessageFormat(source, language === "nl" ? "nl-NL" : "en-GB");
    formats.set(key, format);
  }
  return String(format.format(args));
}

/** The text of `key` in the active language, with `args` filled in. */
export function t(key: MessageKey, args?: MessageArgs): string {
  const source = messages?.[key] ?? key;
  const inline = INLINE_ARGS[key];
  if (args === undefined || inline === undefined) return formatted(key, source, args);
  const values: Record<string, string | number | Date> = { ...args };
  for (const name of inline) {
    const value = values[name];
    if (typeof value === "string") values[name] = inlineLabel(value, source, name);
  }
  return formatted(key, source, values);
}

/** Whether the active bundle holds `key`. */
export function hasKey(key: string): key is MessageKey {
  return messages !== null && Object.hasOwn(messages, key);
}

/** The families of wire values the server sends, each with the values of `ENUMS`. */
export type EnumFamily =
  | "status"
  | "audit.action"
  | "revision.event"
  | "source"
  | "leafAction"
  | "capability"
  | "userStatus"
  | "redirect.origin"
  | "redirect.type"
  | "asset.type"
  | "trash.kind"
  | "theme"
  | "language"
  | "panel.kind"
  | "error.kind";

/** A wire value in camel case, with dots and underscores as word breaks: `restored_from_trash` → `restoredFromTrash`. */
export function camelCase(value: string): string {
  return value
    .split(/[._]/)
    .filter((part) => part !== "")
    .map((part, index) => (index === 0 ? part : part.charAt(0).toUpperCase() + part.slice(1)))
    .join("");
}

/** The key of a wire value of a family: `${family}.${camelCase(value)}`. */
export function enumKey(family: EnumFamily, value: string): string {
  return `${family}.${camelCase(value)}`;
}

/** The text of a wire value the server sends. */
export function tEnum(family: EnumFamily, value: string): string {
  const key = enumKey(family, value);
  return hasKey(key) ? t(key) : value;
}

/** The texts of the message keys the registered extensions declare, in the admin language. */
let extensionMessages: Readonly<Record<string, { key?: unknown; text?: unknown }>> = {};

/** Sets the texts of the extensions' message keys: `labels.messages` of `resource_describe`. */
export function setExtensionMessages(
  texts: Readonly<Record<string, { key?: unknown; text?: unknown }>>,
): void {
  extensionMessages = texts;
}

/**
 * The text of a message key the server sends: a core key, else an extension's registered message;
 * an unknown key reads as `validation.invalid`.
 */
export function tMessage(key: string, args?: Readonly<Record<string, string | number>>): string {
  if (hasKey(key)) return t(key, args);
  const text = extensionMessages[key]?.text;
  return typeof text === "string" ? text : t("validation.invalid");
}

/** A schema label in the admin language: the language's value when present and not empty, else English. */
export function pickLabel(
  labels: Readonly<{ en: string } & Partial<Record<string, string>>>,
  lang: Language,
): string {
  const value = labels[lang];
  return value !== undefined && value.trim() !== "" ? value : labels.en;
}

// The site's own interface strings, in every language the site has. Oxleaf supplies the locale of
// the current site; the texts belong to the site.

export const strings = {
  en: {
    readMore: "Read more",
    "category.empty": "There are no articles in this category yet.",
    "notFound.title": "Page not found",
    "notFound.home": "Back to the home page",
    "language.switch": "Language",
    published: "Published",
  },
  nl: {
    readMore: "Lees meer",
    "category.empty": "Er staan nog geen artikelen in deze categorie.",
    "notFound.title": "Pagina niet gevonden",
    "notFound.home": "Terug naar de startpagina",
    "language.switch": "Taal",
    published: "Gepubliceerd",
  },
} as const;

export type StringKey = keyof (typeof strings)["en"];

/** The text of `key` for a locale; English for a locale the site has no strings for. */
export function t(locale: string, key: StringKey): string {
  const dictionary = locale in strings ? strings[locale as keyof typeof strings] : strings.en;
  return dictionary[key];
}

// The slug rule of the server, in the browser: the suggestion a new leaf's slug field shows while
// the title is typed. The server normalizes again and is authoritative.

/** Letters that Unicode decomposition does not turn into ASCII. */
const REPLACEMENTS: Readonly<Record<string, string>> = {
  ß: "ss",
  æ: "ae",
  œ: "oe",
  ø: "o",
  đ: "d",
  ð: "d",
  þ: "th",
  ł: "l",
  ħ: "h",
  ı: "i",
  ĳ: "ij",
  ŋ: "n",
  ĸ: "k",
  ſ: "s",
};

/** The longest slug. */
const MAX_LENGTH = 100;

/**
 * Text as a slug: lower case, the replacement table, accents removed, every run of other
 * characters one hyphen, no hyphen at either end, at most 100 characters. The result is a valid
 * slug or the empty string.
 */
export function slugify(input: string): string {
  const replaced = input
    .toLowerCase()
    .replace(/[ßæœøđðþłħıĳŋĸſ]/gu, (char) => REPLACEMENTS[char] ?? char);
  const plain = replaced.normalize("NFD").replace(/\p{Mn}/gu, "");
  const slug = plain.replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
  return slug.length <= MAX_LENGTH ? slug : slug.slice(0, MAX_LENGTH).replace(/-+$/, "");
}

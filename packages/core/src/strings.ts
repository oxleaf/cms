/** Messages resolved for one site. Simple strings travel as plain text. */
export type SiteStrings = Record<string, string | { locale: string; parts: Part[] }>;
export type StringArguments = Record<string, string | number | boolean>;
export type Translate = (key: string, args?: StringArguments) => string;

type Choice = { name: string; cases: Record<string, Part[]> };
type Part =
  { text: string } | { argument: string } | { select: Choice } | { plural: Choice } | "pound";

/** Format the instructions compiled by Oxleaf. The result is text, including all arguments. */
export function translate(
  strings: SiteStrings | undefined,
  key: string,
  args: StringArguments = {},
): string {
  const message = strings && Object.hasOwn(strings, key) ? strings[key] : undefined;
  if (message === undefined) throw new Error(`Unknown site string: ${key}`);
  if (typeof message === "string") return message;

  function argument(name: string) {
    const value = Object.hasOwn(args, name) ? args[name] : undefined;
    if (typeof value !== "string" && typeof value !== "boolean" && !Number.isFinite(value)) {
      throw new Error(`${key}: expected a string, number or boolean for ${name}`);
    }
    return value;
  }

  let rules: Intl.PluralRules | undefined;
  const { locale, parts } = message;
  function render(branch: Part[], pound: string): string {
    let output = "";
    for (const part of branch) {
      if (part === "pound") {
        output += pound;
      } else if ("text" in part) {
        output += part.text;
      } else if ("argument" in part) {
        output += String(argument(part.argument));
      } else if ("select" in part) {
        const { name, cases } = part.select;
        const value = String(argument(name));
        output += render((Object.hasOwn(cases, value) ? cases[value] : cases.other)!, pound);
      } else {
        const { name, cases } = part.plural;
        const count = argument(name);
        if (typeof count !== "number") throw new Error(`${key}: expected a number for ${name}`);
        rules ??= new Intl.PluralRules(locale, { maximumFractionDigits: 20 });
        output += render(
          cases[`=${count}`] ?? cases[rules.select(count)] ?? cases.other!,
          String(count),
        );
      }
    }
    return output;
  }
  return render(parts, "");
}

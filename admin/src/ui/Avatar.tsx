import { clsx } from "clsx";

/** The initials of a name: the first letters of its first two words, or its first two letters. */
export function initials(name: string): string {
  const words = name
    .trim()
    .split(/\s+/u)
    .filter((word) => word !== "");
  const letters =
    words.length >= 2
      ? `${Array.from(words[0] ?? "")[0] ?? ""}${Array.from(words[1] ?? "")[0] ?? ""}`
      : Array.from(words[0] ?? "")
          .slice(0, 2)
          .join("");
  return letters.toLocaleUpperCase();
}

/**
 * A person's initials in a 32 px circle: in the accent for the signed-in user, neutral for anyone
 * else (admin-visual.md 4.1). Hidden from assistive technology: the name stands beside it.
 */
export function Avatar({ name, current }: { name: string; current: boolean }) {
  return (
    <span
      aria-hidden="true"
      className={clsx(
        "inline-flex size-8 shrink-0 items-center justify-center rounded-full text-xs font-semibold",
        current ? "bg-accent-subtle text-accent" : "bg-surface-sunken text-body",
      )}
    >
      {initials(name)}
    </span>
  );
}

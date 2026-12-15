import { clsx } from "clsx";

/**
 * Words that are shown but are no text of the element they sit in: CSS paints them from a data
 * attribute, and assistive technology skips them. A control uses it for words its name leaves out
 * (initials beside a name), so its visible text stays inside its name (WCAG 2.5.3). Find in page,
 * selection and axe's contrast check do not see these words either.
 */
export function VisualText({ text, className }: { text: string; className?: string }) {
  return (
    <span
      aria-hidden="true"
      data-text={text}
      className={clsx("before:content-[attr(data-text)]", className)}
    />
  );
}

import { clsx } from "clsx";

/**
 * Words that are shown but are no text of the element they sit in: CSS paints them from a data
 * attribute, and assistive technology skips them. A widget whose name is only part of its visible
 * text (a tree item named by its title, an option named by its label) shows the rest this way, so
 * its visible text stays inside its name (WCAG 2.5.3), and gives the same words to assistive
 * technology as its description, from a visually hidden element.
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

import { ChevronLeft, ChevronRight } from "lucide-react";
import { IconButton } from "./Button";
import { Icon } from "./Icon";

/** The paging of a list: the page text, "Previous page" and "Next page" in a named navigation. */
export function Pagination({
  label,
  previousLabel,
  nextLabel,
  pageText,
  rangeText,
  hasPrevious,
  hasNext,
  onPrevious,
  onNext,
}: {
  label: string;
  previousLabel: string;
  nextLabel: string;
  pageText: string;
  /** The rows of the page ("1–20 of 25"), at the start of the row, where nothing else shows them. */
  rangeText?: string | undefined;
  hasPrevious: boolean;
  hasNext: boolean;
  onPrevious: () => void;
  onNext: () => void;
}) {
  return (
    <nav aria-label={label} className="flex items-center justify-end gap-[7px]">
      {rangeText === undefined ? null : (
        <span className="mr-auto text-sm text-muted">{rangeText}</span>
      )}
      <span className="mr-1.5 text-sm text-body">{pageText}</span>
      <IconButton
        variant="secondary"
        label={previousLabel}
        disabled={!hasPrevious}
        onClick={onPrevious}
      >
        <Icon icon={ChevronLeft} name="chevron-left" />
      </IconButton>
      <IconButton variant="secondary" label={nextLabel} disabled={!hasNext} onClick={onNext}>
        <Icon icon={ChevronRight} name="chevron-right" />
      </IconButton>
    </nav>
  );
}

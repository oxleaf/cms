import { ChevronLeft, ChevronRight } from "lucide-react";
import { Button } from "./Button";
import { Icon } from "./Icon";

/** The paging of a list: "Previous page", the page text and "Next page" in a named navigation. */
export function Pagination({
  label,
  previousLabel,
  nextLabel,
  pageText,
  hasPrevious,
  hasNext,
  onPrevious,
  onNext,
}: {
  label: string;
  previousLabel: string;
  nextLabel: string;
  pageText: string;
  hasPrevious: boolean;
  hasNext: boolean;
  onPrevious: () => void;
  onNext: () => void;
}) {
  return (
    <nav aria-label={label} className="flex items-center gap-3">
      <Button disabled={!hasPrevious} onClick={onPrevious}>
        <Icon icon={ChevronLeft} name="chevron-left" />
        {previousLabel}
      </Button>
      <span className="text-base text-muted">{pageText}</span>
      <Button disabled={!hasNext} onClick={onNext}>
        {nextLabel}
        <Icon icon={ChevronRight} name="chevron-right" />
      </Button>
    </nav>
  );
}

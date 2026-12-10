import { Progress } from "@base-ui/react/progress";

/** A progress bar; `value` from 0 to 100, or `null` while it is unknown. */
export function ProgressBar({ label, value }: { label: string; value: number | null }) {
  return (
    <Progress.Root value={value} aria-label={label} className="w-full">
      <Progress.Track className="h-1.5 overflow-hidden rounded-full bg-surface-sunken">
        <Progress.Indicator className="h-full bg-accent transition-all duration-(--duration-base)" />
      </Progress.Track>
    </Progress.Root>
  );
}

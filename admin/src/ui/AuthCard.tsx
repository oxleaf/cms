import type { ReactNode } from "react";
import { BrandLogo } from "./BrandLogo";

/** A crosshair marker on a corner of the card: two 1 px lines, 9 px long. */
function Corner({ className }: { className: string }) {
  return (
    <span
      aria-hidden="true"
      data-crosshair=""
      className={`pointer-events-none absolute size-[9px] before:absolute before:top-1 before:left-0 before:h-px before:w-[9px] before:bg-border-strong after:absolute after:top-0 after:left-1 after:h-[9px] after:w-px after:bg-border-strong ${className}`}
    />
  );
}

/**
 * The card of the sign-in screens: the logo once, the heading and the form, optically centred on
 * `bg`. Its four edges run on as full-bleed hairlines, with a crosshair marker on each corner
 * (admin-visual.md 8.1).
 */
export function AuthCard({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="relative -mt-[6vh] w-full max-w-[400px] border border-border-default bg-surface px-8 pt-8 pb-9">
      <span
        aria-hidden="true"
        className="pointer-events-none absolute -top-px left-1/2 h-px w-[200vw] -translate-x-1/2 bg-border-default"
      />
      <span
        aria-hidden="true"
        className="pointer-events-none absolute -bottom-px left-1/2 h-px w-[200vw] -translate-x-1/2 bg-border-default"
      />
      <span
        aria-hidden="true"
        className="pointer-events-none absolute top-1/2 -left-px h-[200vh] w-px -translate-y-1/2 bg-border-default"
      />
      <span
        aria-hidden="true"
        className="pointer-events-none absolute top-1/2 -right-px h-[200vh] w-px -translate-y-1/2 bg-border-default"
      />
      <Corner className="-top-[5px] -left-[5px]" />
      <Corner className="-top-[5px] -right-[5px]" />
      <Corner className="-bottom-[5px] -left-[5px]" />
      <Corner className="-right-[5px] -bottom-[5px]" />
      <div className="mb-5 flex justify-center">
        <BrandLogo height={32} />
      </div>
      <h1 tabIndex={-1} className="mb-6 text-center text-xl font-semibold text-text">
        {title}
      </h1>
      {children}
    </div>
  );
}

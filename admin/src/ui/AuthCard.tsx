import type { ReactNode } from "react";
import { BrandLogo } from "./BrandLogo";

/** The card of the sign-in screens: the logo, the heading and the form, centred on `bg`. */
export function AuthCard({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="w-full max-w-[400px] rounded-xl border border-border-default bg-surface p-8 shadow-raised">
      <div className="mb-6 flex justify-center">
        <BrandLogo />
      </div>
      <h1 tabIndex={-1} className="mb-6 text-center text-xl font-semibold text-text">
        {title}
      </h1>
      {children}
    </div>
  );
}

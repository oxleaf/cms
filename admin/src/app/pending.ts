import { useEffect, useState } from "react";
import { PENDING_SKELETON_MS } from "../lib/timing";

/** True once `active` has been true for `ms` milliseconds; false as soon as it is false. */
export function useDelayedFlag(active: boolean, ms: number = PENDING_SKELETON_MS): boolean {
  const [shown, setShown] = useState(false);
  useEffect(() => {
    if (!active) return undefined;
    const timer = setTimeout(() => {
      setShown(true);
    }, ms);
    return () => {
      clearTimeout(timer);
      setShown(false);
    };
  }, [active, ms]);
  return active && shown;
}

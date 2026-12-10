import { useMemo } from "react";
import type { ViewProps } from "../app/views";
import { createLeafForm } from "../form/model";

/** The view `leaf.edit`: the one leaf form of the edit screen. */
export default function View({ props }: ViewProps) {
  const form = useMemo(() => createLeafForm(props["leaf"]), [props]);
  return <section data-view="leaf.edit" data-loaded={form.leaf === undefined ? "no" : "yes"} />;
}

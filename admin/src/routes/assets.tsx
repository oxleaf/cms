import type { ViewProps } from "../app/views";

/** The view `assets`. */
export default function View({ props }: ViewProps) {
  return <section data-view="assets" data-props={Object.keys(props).length} />;
}

import type { ViewProps } from "../app/views";

/** The view `leaf.revisions`. */
export default function View({ props }: ViewProps) {
  return <section data-view="leaf.revisions" data-props={Object.keys(props).length} />;
}

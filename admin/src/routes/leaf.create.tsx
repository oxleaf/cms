import type { ViewProps } from "../app/views";

/** The view `leaf.create`. */
export default function View({ props }: ViewProps) {
  return <section data-view="leaf.create" data-props={Object.keys(props).length} />;
}

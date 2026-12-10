import type { ViewProps } from "../app/views";

/** The view `resource.index`. */
export default function View({ props }: ViewProps) {
  return <section data-view="resource.index" data-props={Object.keys(props).length} />;
}

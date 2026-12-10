import type { ViewProps } from "../app/views";

/** The view `resource.form`. */
export default function View({ props }: ViewProps) {
  return <section data-view="resource.form" data-props={Object.keys(props).length} />;
}

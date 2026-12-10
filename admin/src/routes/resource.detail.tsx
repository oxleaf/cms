import type { ViewProps } from "../app/views";

/** The view `resource.detail`. */
export default function View({ props }: ViewProps) {
  return <section data-view="resource.detail" data-props={Object.keys(props).length} />;
}

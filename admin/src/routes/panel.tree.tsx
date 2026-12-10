import type { ViewProps } from "../app/views";

/** The view `panel.tree`. */
export default function View({ props }: ViewProps) {
  return <section data-view="panel.tree" data-props={Object.keys(props).length} />;
}

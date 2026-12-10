import type { ViewProps } from "../app/views";

/** The view `panel.list`. */
export default function View({ props }: ViewProps) {
  return <section data-view="panel.list" data-props={Object.keys(props).length} />;
}

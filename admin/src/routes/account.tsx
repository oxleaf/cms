import type { ViewProps } from "../app/views";

/** The view `account`. */
export default function View({ props }: ViewProps) {
  return <section data-view="account" data-props={Object.keys(props).length} />;
}

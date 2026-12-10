import type { ViewProps } from "../app/views";

/** The view `asset.detail`. */
export default function View({ props }: ViewProps) {
  return <section data-view="asset.detail" data-props={Object.keys(props).length} />;
}

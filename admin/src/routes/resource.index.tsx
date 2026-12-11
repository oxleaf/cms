import type { ViewProps } from "../app/views";
import { IndexView } from "../resource/views/views";

/** The view `resource.index`. */
export default function View({ props }: ViewProps) {
  return <IndexView props={props} />;
}

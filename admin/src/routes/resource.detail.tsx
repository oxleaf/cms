import type { ViewProps } from "../app/views";
import { DetailView } from "../resource/views/views";

/** The view `resource.detail`. */
export default function View({ props }: ViewProps) {
  return <DetailView props={props} />;
}

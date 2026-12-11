import type { ViewProps } from "../app/views";
import { FormView } from "../resource/views/views";

/** The view `resource.form`. */
export default function View({ props }: ViewProps) {
  return <FormView props={props} />;
}

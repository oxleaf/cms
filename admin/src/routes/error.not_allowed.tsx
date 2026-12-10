import { t } from "../i18n";

/** The screen of a leaf that cannot be created here. */
export default function View() {
  return <h1>{t("error.notAllowed")}</h1>;
}

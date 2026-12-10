import { t } from "../i18n";

/** The permission-denied screen. */
export default function View() {
  return <h1>{t("error.denied")}</h1>;
}

import { ScreenHeading } from "../app/ScreenHeading";
import { t } from "../i18n";
import { Link } from "../ui/Link";

/** The not-found screen. */
export default function View() {
  return (
    <section className="flex max-w-xl flex-col gap-3">
      <ScreenHeading title={t("error.notFound")} />
      <p>
        <Link to="/admin">{t("error.home")}</Link>
      </p>
    </section>
  );
}

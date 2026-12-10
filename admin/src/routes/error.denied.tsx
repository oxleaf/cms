import { ScreenHeading } from "../app/ScreenHeading";
import { t } from "../i18n";
import { Link } from "../ui/Link";

/** The permission-denied screen. */
export default function View() {
  return (
    <section className="flex max-w-xl flex-col gap-3">
      <ScreenHeading title={t("error.denied")} />
      <p className="text-base text-muted">{t("error.deniedText")}</p>
      <p>
        <Link to="/admin">{t("error.home")}</Link>
      </p>
    </section>
  );
}

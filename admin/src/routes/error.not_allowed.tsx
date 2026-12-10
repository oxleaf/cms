import { useAdminRouter } from "../app/adminRouter";
import { ScreenHeading } from "../app/ScreenHeading";
import { t } from "../i18n";
import { Link } from "../ui/Link";

/** The screen of a leaf that cannot be created here, with a link back to the site's panels. */
export default function View() {
  const screen = useAdminRouter().useScreen();
  const site = screen.params["site"];
  return (
    <section className="flex max-w-xl flex-col gap-3">
      <ScreenHeading title={t("error.notAllowed")} />
      <p>
        <Link to={site === undefined ? "/admin" : `/admin/sites/${site}`}>
          {t("error.notAllowedBack")}
        </Link>
      </p>
    </section>
  );
}

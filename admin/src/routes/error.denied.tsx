import { ScreenHeading } from "../app/ScreenHeading";
import { t } from "../i18n";
import { DeniedDrawing } from "../ui/drawings/DeniedDrawing";
import { EmptyState } from "../ui/EmptyState";
import { Link } from "../ui/Link";

/** The permission-denied screen: the closed panel of the drawings, 403 as its dimension. */
export default function View() {
  return (
    <section>
      <EmptyState
        drawing={<DeniedDrawing />}
        heading={
          <ScreenHeading
            title={t("error.denied")}
            className="text-xl font-semibold text-text outline-none"
          />
        }
      >
        <p className="text-base text-muted">{t("error.deniedText")}</p>
        <p>
          <Link to="/admin">{t("error.home")}</Link>
        </p>
      </EmptyState>
    </section>
  );
}

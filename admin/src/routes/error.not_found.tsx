import { ScreenHeading } from "../app/ScreenHeading";
import { t } from "../i18n";
import { NotFoundDrawing } from "../ui/drawings/NotFoundDrawing";
import { EmptyState } from "../ui/EmptyState";
import { Link } from "../ui/Link";

/** The not-found screen: the ghost panel of the drawings, 404 as its dimension. */
export default function View() {
  return (
    <section>
      <EmptyState
        drawing={<NotFoundDrawing />}
        heading={
          <ScreenHeading
            title={t("error.notFound")}
            className="text-xl font-semibold text-text outline-none"
          />
        }
      >
        <p>
          <Link to="/admin">{t("error.home")}</Link>
        </p>
      </EmptyState>
    </section>
  );
}

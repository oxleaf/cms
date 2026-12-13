import { useState, type SubmitEvent } from "react";
import { useDocumentTitle } from "../app/title";
import { useData } from "../data/context";
import { t } from "../i18n";
import { AuthCard } from "../ui/AuthCard";
import { Button } from "../ui/Button";
import { Link } from "../ui/Link";
import { TextInput } from "../ui/TextInput";

/** The view `auth.forgot`: ask for a reset link. The answer is the same for every address. */
export default function View() {
  const data = useData();
  const title = t("auth.forgot.title");
  useDocumentTitle(title);
  const [email, setEmail] = useState("");
  const [sent, setSent] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);

  const submit = async (event: SubmitEvent) => {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setFailed(false);
    try {
      await data.session("password_forgot", { email });
      setSent(email);
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <AuthCard title={title}>
      {sent === null ? (
        <form className="flex flex-col gap-4" onSubmit={(event) => void submit(event)}>
          {failed ? (
            <p role="alert" className="text-base text-danger">
              {t("error.actionFailed")}
            </p>
          ) : null}
          <TextInput
            label={t("auth.email")}
            type="email"
            name="email"
            autoComplete="username"
            autoFocus
            required
            value={email}
            onChange={(event) => {
              setEmail(event.target.value);
            }}
          />
          <Button type="submit" variant="primary" busy={busy}>
            {t("auth.forgot.submit")}
          </Button>
        </form>
      ) : (
        <p role="status" className="text-base text-text">
          {t("auth.forgot.sent", { email: sent })}
        </p>
      )}
      <p className="mt-4 text-center">
        <Link to="/admin/login">{t("auth.forgot.back")}</Link>
      </p>
    </AuthCard>
  );
}

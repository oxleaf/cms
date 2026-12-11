import { useEffect, useState, type SubmitEvent } from "react";
import { checkPair, fragmentToken, PasswordPair, problemOn, type PairErrors } from "../app/auth";
import { setFlash } from "../app/flash";
import { useDocumentTitle } from "../app/title";
import { useData } from "../data/context";
import { AdminError } from "../data/errors";
import { t } from "../i18n";
import { AuthCard } from "../ui/AuthCard";
import { Button } from "../ui/Button";
import { Link } from "../ui/Link";

const NO_ERRORS: PairErrors = { password: null, confirm: null };

/**
 * The view `auth.reset`: choose a new password with the token of the URL fragment. Unknown, used
 * and expired tokens read the same. Only an answered check says the token is unusable: a check that
 * fails shows `error.actionFailed` with "Try again" (admin-architecture.md 11.1).
 */
export default function View() {
  const data = useData();
  const title = t("auth.reset.title");
  useDocumentTitle(title);
  const [token] = useState(() => fragmentToken());
  const [state, setState] = useState<"checking" | "pending" | "invalid" | "unchecked">(
    token === null ? "invalid" : "checking",
  );
  const [values, setValues] = useState({ password: "", confirm: "" });
  const [errors, setErrors] = useState<PairErrors>(NO_ERRORS);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);

  // The check runs whenever the state is `checking`: on mount, and again after "Try again".
  const checking = state === "checking";
  useEffect(() => {
    if (token === null || !checking) return undefined;
    let active = true;
    data.session("password_reset_check", { token }).then(
      (answer) => {
        if (active) setState(answer.token_state === "pending" ? "pending" : "invalid");
      },
      () => {
        if (active) setState("unchecked");
      },
    );
    return () => {
      active = false;
    };
  }, [data, token, checking]);

  const submit = async (event: SubmitEvent) => {
    event.preventDefault();
    if (busy || token === null) return;
    const checked = checkPair(values.password, values.confirm);
    setErrors(checked);
    if (checked.password !== null || checked.confirm !== null) return;
    setBusy(true);
    setFailed(false);
    try {
      await data.session("password_reset", { token, password: values.password });
      setFlash("passwordChanged");
      window.location.assign("/admin/login");
    } catch (failure) {
      setBusy(false);
      if (failure instanceof AdminError && failure.kind === "conflict") {
        setState("invalid");
        return;
      }
      const problem = problemOn(failure, "password");
      if (problem === null) setFailed(true);
      else setErrors({ password: problem, confirm: null });
    }
  };

  return (
    <AuthCard title={title}>
      {state === "invalid" ? (
        <div className="flex flex-col gap-4">
          <p role="alert" className="text-base text-danger">
            {t("auth.reset.invalid")}
          </p>
          <Link to="/admin/forgot-password">{t("auth.reset.requestNew")}</Link>
        </div>
      ) : state === "unchecked" ? (
        <div className="flex flex-col items-start gap-4">
          <p role="alert" className="text-base text-danger">
            {t("error.actionFailed")}
          </p>
          <Button
            onClick={() => {
              setState("checking");
            }}
          >
            {t("common.tryAgain")}
          </Button>
        </div>
      ) : state === "pending" ? (
        <form className="flex flex-col gap-4" onSubmit={(event) => void submit(event)}>
          {failed ? (
            <p role="alert" className="text-base text-danger">
              {t("error.actionFailed")}
            </p>
          ) : null}
          <PasswordPair
            autoFocus
            labels={{ password: t("auth.reset.newPassword"), confirm: t("auth.reset.confirm") }}
            errors={errors}
            onChange={(password, confirm) => {
              setValues({ password, confirm });
            }}
          />
          <Button type="submit" variant="primary" busy={busy}>
            {t("auth.reset.submit")}
          </Button>
        </form>
      ) : (
        <div aria-busy="true" className="h-24" />
      )}
    </AuthCard>
  );
}

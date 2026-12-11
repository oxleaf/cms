import { useEffect, useState, type SubmitEvent } from "react";
import { checkPair, fragmentToken, PasswordPair, problemOn, type PairErrors } from "../app/auth";
import { signInTarget } from "../app/redirect";
import { useAdminRouter } from "../app/adminRouter";
import { useDocumentTitle } from "../app/title";
import { useData } from "../data/context";
import { AdminError } from "../data/errors";
import { t } from "../i18n";
import { AuthCard } from "../ui/AuthCard";
import { Button } from "../ui/Button";

const NO_ERRORS: PairErrors = { password: null, confirm: null };

type State =
  | { kind: "checking" }
  | { kind: "pending"; email: string }
  | { kind: "expired" }
  | { kind: "unchecked" };

/**
 * The view `auth.invitation`: set a password with the token of the URL fragment and sign in. An
 * expired and an unknown invitation read the same. Only an answered check says the invitation is
 * unusable: a check that fails shows `error.actionFailed` with "Try again"
 * (admin-architecture.md 11.1).
 */
export default function View() {
  const data = useData();
  const router = useAdminRouter();
  const screen = router.useScreen();
  const title = t("auth.invite.title");
  useDocumentTitle(title);
  const [token] = useState(() => fragmentToken());
  const [state, setState] = useState<State>(
    token === null ? { kind: "expired" } : { kind: "checking" },
  );
  const [values, setValues] = useState({ password: "", confirm: "" });
  const [errors, setErrors] = useState<PairErrors>(NO_ERRORS);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);

  // The check runs whenever the state is `checking`: on mount, and again after "Try again".
  const checking = state.kind === "checking";
  useEffect(() => {
    if (token === null || !checking) return undefined;
    let active = true;
    data.session("invitation_check", { token }).then(
      (answer) => {
        if (!active) return;
        setState(
          answer.token_state === "pending" && answer.email !== undefined
            ? { kind: "pending", email: answer.email }
            : { kind: "expired" },
        );
      },
      () => {
        if (active) setState({ kind: "unchecked" });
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
      await data.session("invitation_accept", { token, password: values.password });
      window.location.assign(signInTarget(screen.query["redirect"]));
    } catch (failure) {
      setBusy(false);
      if (failure instanceof AdminError && failure.kind === "conflict") {
        setState({ kind: "expired" });
        return;
      }
      const problem = problemOn(failure, "password");
      if (problem === null) setFailed(true);
      else setErrors({ password: problem, confirm: null });
    }
  };

  return (
    <AuthCard title={title}>
      {state.kind === "expired" ? (
        <p role="alert" className="text-base text-danger">
          {t("auth.invite.expired")}
        </p>
      ) : state.kind === "unchecked" ? (
        <div className="flex flex-col items-start gap-4">
          <p role="alert" className="text-base text-danger">
            {t("error.actionFailed")}
          </p>
          <Button
            onClick={() => {
              setState({ kind: "checking" });
            }}
          >
            {t("common.tryAgain")}
          </Button>
        </div>
      ) : state.kind === "pending" ? (
        <form className="flex flex-col gap-4" onSubmit={(event) => void submit(event)}>
          <p className="text-base text-text">{t("auth.invite.text", { email: state.email })}</p>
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
            {t("auth.invite.submit")}
          </Button>
        </form>
      ) : (
        <div aria-busy="true" className="h-24" />
      )}
    </AuthCard>
  );
}

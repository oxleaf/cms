import { useRef, useState, useSyncExternalStore } from "react";
import { t } from "../i18n";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { DialogActions } from "../ui/DialogActions";
import { TextInput } from "../ui/TextInput";
import type { Reauth, ReauthProblem } from "./reauth";

function problemText(problem: ReauthProblem | null): string | null {
  if (problem === null) return null;
  if (problem.kind === "invalid") return t("auth.invalid");
  if (problem.kind === "throttled") return t("auth.throttled", { seconds: problem.seconds });
  return t("error.actionFailed");
}

/**
 * "Your session has expired": the session's email as text and the password. It stays open until
 * the user signs in again or signs out; the screen below keeps its state.
 */
export default function ReauthDialog({ reauth, email }: { reauth: Reauth; email: string }) {
  const state = useSyncExternalStore(reauth.subscribe, reauth.getState);
  const [password, setPassword] = useState("");
  const [opened, setOpened] = useState(state.opened);
  const inputRef = useRef<HTMLInputElement>(null);
  if (opened !== state.opened) {
    setOpened(state.opened);
    setPassword("");
  }
  return (
    <Dialog
      open={state.open}
      onOpenChange={() => {
        // The dialog closes only by signing in again or signing out.
      }}
      title={t("auth.session.title")}
      description={t("auth.session.text")}
      initialFocus={inputRef}
    >
      <form
        className="flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          void reauth.submit(email, password);
        }}
      >
        <p className="text-base text-text">{email}</p>
        <TextInput
          ref={inputRef}
          type="password"
          autoComplete="current-password"
          label={t("auth.password")}
          value={password}
          error={problemText(state.problem)}
          onChange={(event) => {
            setPassword(event.target.value);
          }}
        />
        <DialogActions>
          <Button
            variant="ghost"
            onClick={() => {
              reauth.signOut();
            }}
          >
            {t("auth.session.signOut")}
          </Button>
          <Button type="submit" variant="primary" busy={state.busy}>
            {t("auth.signIn.submit")}
          </Button>
        </DialogActions>
      </form>
    </Dialog>
  );
}

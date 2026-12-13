import { ActionBar } from "../app/ActionBar";
import { useState, type SubmitEvent } from "react";
import { checkPair, problemOn } from "../app/auth";
import { ScreenHeading } from "../app/ScreenHeading";
import { useData } from "../data/context";
import { AdminError, actionErrorEffect, retryAfterSeconds } from "../data/errors";
import { useSession, useSessionStore } from "../data/session";
import { setLanguage, t, tEnum, type Language } from "../i18n";
import { Button } from "../ui/Button";
import { RadioGroup } from "../ui/RadioGroup";
import { Select } from "../ui/Select";
import { TextInput } from "../ui/TextInput";
import { applyTheme, type ThemeSetting } from "../ui/theme";
import { useToasts, type Toasts } from "../ui/Toast";

const LANGUAGES: readonly Language[] = ["en", "nl"];
const THEMES: readonly ThemeSetting[] = ["system", "light", "dark"];

/** The toast of an action that failed, by its error kind; never a success. */
function failureToast(toasts: Toasts, failure: unknown): void {
  const error =
    failure instanceof AdminError ? failure : new AdminError("internal", 0, String(failure));
  switch (actionErrorEffect(error.kind)) {
    case "denied":
      toasts.error(t("error.actionDenied"));
      break;
    case "rate_limited":
      toasts.error(t("error.rateLimited", { seconds: retryAfterSeconds(error) ?? 0 }));
      break;
    default:
      toasts.error(t("error.actionFailed"));
  }
}

/** The view `account`: the user's own profile, admin language, theme and password. */
export default function View() {
  const data = useData();
  const store = useSessionStore();
  const session = useSession();
  const toasts = useToasts();
  const title = t("account.title");
  const user = session?.user ?? null;

  const [name, setName] = useState(user?.name ?? "");
  const [nameError, setNameError] = useState<string | null>(null);
  const [savingName, setSavingName] = useState(false);
  const [language, setLanguageValue] = useState<Language>(user?.admin_language ?? "en");
  const [theme, setTheme] = useState<ThemeSetting>(user?.theme ?? "system");
  const [passwords, setPasswords] = useState({ current: "", next: "", confirm: "" });
  const [passwordErrors, setPasswordErrors] = useState<{
    current: string | null;
    next: string | null;
    confirm: string | null;
  }>({ current: null, next: null, confirm: null });
  const [changingPassword, setChangingPassword] = useState(false);

  const refresh = () => store?.refresh(data) ?? Promise.resolve();

  const saveProfile = async (event: SubmitEvent) => {
    event.preventDefault();
    if (savingName) return;
    setSavingName(true);
    setNameError(null);
    try {
      await data.dispatch("account_update", { name });
      await refresh();
      toasts.success(t("toast.saved"));
    } catch (failure) {
      const problem = problemOn(failure, "name");
      if (problem === null) failureToast(toasts, failure);
      else setNameError(problem);
    } finally {
      setSavingName(false);
    }
  };

  const chooseLanguage = async (next: Language) => {
    const previous = language;
    setLanguageValue(next);
    try {
      await data.dispatch("account_update", { admin_language: next });
      await setLanguage(next);
      await refresh();
      toasts.success(t("account.saved"));
    } catch (failure) {
      setLanguageValue(previous);
      failureToast(toasts, failure);
    }
  };

  const chooseTheme = async (next: ThemeSetting) => {
    const previous = theme;
    setTheme(next);
    applyTheme(next);
    try {
      await data.dispatch("account_update", { theme: next });
      await refresh();
      toasts.success(t("account.saved"));
    } catch (failure) {
      setTheme(previous);
      applyTheme(previous);
      failureToast(toasts, failure);
    }
  };

  const changePassword = async (event: SubmitEvent) => {
    event.preventDefault();
    if (changingPassword) return;
    const pair = checkPair(passwords.next, passwords.confirm);
    setPasswordErrors({ current: null, next: pair.password, confirm: pair.confirm });
    if (pair.password !== null || pair.confirm !== null) return;
    setChangingPassword(true);
    try {
      await data.dispatch("password_change", {
        current_password: passwords.current,
        new_password: passwords.next,
      });
      setPasswords({ current: "", next: "", confirm: "" });
      await refresh();
      toasts.success(t("account.passwordChanged"));
    } catch (failure) {
      const current = problemOn(failure, "current_password");
      const next = problemOn(failure, "new_password");
      if (current === null && next === null) failureToast(toasts, failure);
      else setPasswordErrors({ current, next, confirm: null });
    } finally {
      setChangingPassword(false);
    }
  };

  return (
    <div className="flex flex-col gap-8">
      <ActionBar>
        <ScreenHeading title={title} />
      </ActionBar>
      <div className="flex max-w-[768px] flex-col gap-8">
        <section aria-labelledby="account-profile" className="flex flex-col gap-4">
          <h2 id="account-profile" className="text-lg font-semibold">
            {t("account.profile")}
          </h2>
          <form className="flex flex-col gap-4" onSubmit={(event) => void saveProfile(event)}>
            <TextInput
              label={t("account.name")}
              name="name"
              autoComplete="name"
              value={name}
              error={nameError}
              onChange={(event) => {
                setName(event.target.value);
              }}
            />
            <div className="flex flex-col gap-1">
              <span className="text-base font-medium">{t("account.email")}</span>
              <span className="text-base text-muted">{user?.email}</span>
            </div>
            <div>
              <Button type="submit" busy={savingName}>
                {t("account.saveProfile")}
              </Button>
            </div>
          </form>
        </section>

        <section aria-labelledby="account-preferences" className="flex flex-col gap-4">
          <h2 id="account-preferences" className="text-lg font-semibold">
            {t("account.preferences")}
          </h2>
          <Select
            label={t("account.language")}
            value={language}
            options={LANGUAGES.map((value) => ({ value, label: tEnum("language", value) }))}
            onValueChange={(next) => {
              if (next !== language) void chooseLanguage(next);
            }}
          />
          <RadioGroup
            label={t("account.theme")}
            value={theme}
            options={THEMES.map((value) => ({ value, label: tEnum("theme", value) }))}
            onValueChange={(next) => {
              if (next !== theme) void chooseTheme(next);
            }}
          />
        </section>

        <section aria-labelledby="account-password" className="flex flex-col gap-4">
          <h2 id="account-password" className="text-lg font-semibold">
            {t("account.password")}
          </h2>
          <form className="flex flex-col gap-4" onSubmit={(event) => void changePassword(event)}>
            <TextInput
              label={t("account.currentPassword")}
              type="password"
              name="current-password"
              autoComplete="current-password"
              value={passwords.current}
              error={passwordErrors.current}
              onChange={(event) => {
                setPasswords({ ...passwords, current: event.target.value });
              }}
            />
            <TextInput
              label={t("account.newPassword")}
              type="password"
              name="new-password"
              autoComplete="new-password"
              value={passwords.next}
              error={passwordErrors.next}
              onChange={(event) => {
                setPasswords({ ...passwords, next: event.target.value });
              }}
            />
            <TextInput
              label={t("account.confirmPassword")}
              type="password"
              name="confirm-password"
              autoComplete="new-password"
              value={passwords.confirm}
              error={passwordErrors.confirm}
              onChange={(event) => {
                setPasswords({ ...passwords, confirm: event.target.value });
              }}
            />
            <div>
              <Button type="submit" busy={changingPassword}>
                {t("account.changePassword")}
              </Button>
            </div>
          </form>
        </section>
      </div>
    </div>
  );
}

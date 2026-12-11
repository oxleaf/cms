import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test } from "vitest";
import { createDataStub } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { createRouterStub } from "../../tests/stubs/router";
import { AdminError } from "../data/errors";
import { setMessages, t } from "../i18n";
import english from "../i18n/locales/en.json";
import InvitationView from "../routes/auth.invitation";
import ResetView from "../routes/auth.reset";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  window.history.replaceState(null, "", window.location.pathname + window.location.search);
});

/** A check that rejects with `failure` the first time and answers `answer` after that. */
function failingOnce(failure: AdminError, answer: unknown) {
  let calls = 0;
  return {
    calls: () => calls,
    check: () => {
      calls += 1;
      return calls === 1 ? Promise.reject(failure) : Promise.resolve(answer);
    },
  };
}

test("a rejected reset check shows error.actionFailed instead of the invalid-link message; Try again checks again", async () => {
  window.history.replaceState(null, "", "#reset-token");
  const stub = failingOnce(new AdminError("internal", 500, "boom"), { token_state: "pending" });
  render(
    <FormProviders
      data={createDataStub({ password_reset_check: stub.check })}
      router={createRouterStub({ screen: "auth.reset", view: "auth.reset" }).router}
    >
      <ResetView />
    </FormProviders>,
  );

  expect(await screen.findByText(t("error.actionFailed"))).toBeDefined();
  expect(screen.queryByText(t("auth.reset.invalid"))).toBeNull();
  expect(screen.queryByText(t("auth.reset.requestNew"))).toBeNull();

  await userEvent.click(screen.getByRole("button", { name: t("common.tryAgain") }));

  expect(await screen.findByLabelText(t("auth.reset.newPassword"))).toBeDefined();
  expect(screen.queryByText(t("error.actionFailed"))).toBeNull();
  expect(stub.calls()).toBe(2);
});

test("a rejected invitation check shows error.actionFailed instead of the expired message; Try again checks again", async () => {
  window.history.replaceState(null, "", "#invite-token");
  const stub = failingOnce(new AdminError("network", 0, "offline"), {
    token_state: "pending",
    email: "ivy@oxleaf.test",
  });
  render(
    <FormProviders
      data={createDataStub({ invitation_check: stub.check })}
      router={createRouterStub({ screen: "auth.invitation", view: "auth.invitation" }).router}
    >
      <InvitationView />
    </FormProviders>,
  );

  expect(await screen.findByText(t("error.actionFailed"))).toBeDefined();
  expect(screen.queryByText(t("auth.invite.expired"))).toBeNull();

  await userEvent.click(screen.getByRole("button", { name: t("common.tryAgain") }));

  expect(
    await screen.findByText(t("auth.invite.text", { email: "ivy@oxleaf.test" })),
  ).toBeDefined();
  expect(screen.queryByText(t("error.actionFailed"))).toBeNull();
  expect(stub.calls()).toBe(2);
});

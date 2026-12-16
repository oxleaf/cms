import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { createDataStub } from "../../tests/stubs/data";
import { FormProviders } from "../../tests/stubs/providers";
import { AdminError } from "../data/errors";
import { createSessionStore, SessionContext } from "../data/session";
import { setMessages, t } from "../i18n";
import english from "../i18n/locales/en.json";
import { UserMenu } from "./UserMenu";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.sessionStorage.clear();
});

const ADA = {
  user: {
    id: "u-ada",
    name: "Ada Admin",
    email: "ada@oxleaf.test",
    admin_language: "en",
    theme: "system",
  },
  ui_state: { last_site: "demo-en", sidebar_collapsed: false, recent_leaves: [] },
  access: { capabilities: [], sites: [] },
};

function mount(signOut: () => Promise<unknown>) {
  const data = createDataStub({ sign_out: signOut });
  const location = { assign: vi.fn<(url: string) => void>() };
  render(
    <FormProviders data={data}>
      <SessionContext.Provider value={createSessionStore(ADA)}>
        <UserMenu location={location} />
      </SessionContext.Provider>
    </FormProviders>,
  );
  return { data, location };
}

async function chooseSignOut() {
  await userEvent.click(
    screen.getByRole("button", { name: t("nav.userMenu", { name: "Ada Admin" }) }),
  );
  await userEvent.click(await screen.findByRole("menuitem", { name: t("nav.signOut") }));
}

test("the email is text on the page and the initials beside the name are hidden from assistive technology", () => {
  mount(() => Promise.resolve({}));

  const button = screen.getByRole("button", { name: t("nav.userMenu", { name: "Ada Admin" }) });
  expect(within(button).getByText("ada@oxleaf.test").getAttribute("aria-hidden")).toBeNull();
  expect(within(button).getByText("AA").getAttribute("aria-hidden")).toBe("true");
});

test("a failed sign-out shows error.actionFailed, stays and stores no flash; Try again signs out", async () => {
  vi.spyOn(console, "error").mockImplementation(() => {});
  let attempts = 0;
  const { data, location } = mount(() => {
    attempts += 1;
    return attempts === 1
      ? Promise.reject(new AdminError("unavailable", 503, "down"))
      : Promise.resolve({});
  });

  await chooseSignOut();

  expect(await screen.findByText(t("error.actionFailed"))).toBeDefined();
  expect(location.assign).not.toHaveBeenCalled();
  expect(window.sessionStorage.getItem("oxleaf.flash")).toBeNull();

  await userEvent.click(screen.getByRole("button", { name: t("common.tryAgain") }));

  await waitFor(() => {
    expect(location.assign).toHaveBeenCalledWith("/admin/login");
  });
  expect(window.sessionStorage.getItem("oxleaf.flash")).toBe("signedOut");
  expect(data.calls.filter((call) => call.name === "sign_out")).toHaveLength(2);
});

test("a sign-out answered unauthenticated goes to the sign-in screen with the signed-out flash", async () => {
  const { location } = mount(() =>
    Promise.reject(new AdminError("unauthenticated", 401, "no session")),
  );

  await chooseSignOut();

  await waitFor(() => {
    expect(location.assign).toHaveBeenCalledWith("/admin/login");
  });
  expect(window.sessionStorage.getItem("oxleaf.flash")).toBe("signedOut");
  expect(screen.queryByText(t("error.actionFailed"))).toBeNull();
});

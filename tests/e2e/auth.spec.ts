import type { APIRequestContext, Page } from "./fixture.ts";
import {
  actAs,
  expect,
  FIXTURE_IVY_INVITATION_TOKEN,
  FIXTURE_PASSWORD,
  loginAs,
  mail,
  setAppClock,
  test,
} from "./fixture.ts";

/** A 14-character password. */
const NEW_PASSWORD = "fresh-pass-14c";

async function signIn(page: Page, email: string, password: string): Promise<void> {
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill(password);
  await page.getByLabel("Password").press("Enter");
}

/** AC-AUTH-07's steps: a reset requested for `eddie`; resolves with the link of the mail. */
async function requestReset(page: Page, request: APIRequestContext): Promise<string> {
  await page.goto("/admin/forgot-password");
  await page.getByLabel("Email").fill("eddie@oxleaf.test");
  await page.getByRole("button", { name: "Send reset link" }).click();
  await expect(
    page.getByText(
      "If an account exists for eddie@oxleaf.test, we've sent a link to reset the password.",
    ),
  ).toBeVisible();
  const sent = (await mail(request)).filter((entry) => entry.to === "eddie@oxleaf.test");
  expect(sent).toHaveLength(1);
  const link = sent[0]?.links.find((url) => url.includes("/admin/reset-password/"));
  expect(link, "the mail holds a reset link").toBeDefined();
  return link ?? "";
}

/** AC-AUTH-09's steps: the reset link used to set `NEW_PASSWORD`. */
async function resetPassword(page: Page, link: string): Promise<void> {
  await page.goto(link);
  await page.getByLabel("New password", { exact: true }).fill(NEW_PASSWORD);
  await page.getByLabel("Confirm new password").fill(NEW_PASSWORD);
  await page.getByRole("button", { name: "Change password" }).click();
}

test("AC-AUTH-01 signing in with valid credentials opens the admin home", async ({ page }) => {
  await page.goto("/admin/login");
  await signIn(page, "ada@oxleaf.test", FIXTURE_PASSWORD);

  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/pages$/);
  await expect(page.getByRole("button", { name: "User menu, Ada Admin" })).toBeVisible();
});

test("AC-AUTH-02 a wrong password shows the alert, clears the password and keeps the email", async ({
  page,
}) => {
  await page.goto("/admin/login");
  await signIn(page, "ada@oxleaf.test", "wrong-password-1");

  await expect(page.getByRole("alert")).toContainText("The email or password is incorrect.");
  await expect(page.getByLabel("Password")).toHaveValue("");
  await expect(page.getByLabel("Password")).toBeFocused();
  await expect(page.getByLabel("Email")).toHaveValue("ada@oxleaf.test");
});

test("AC-AUTH-03 a deactivated user cannot sign in", async ({ page }) => {
  await page.goto("/admin/login");
  await signIn(page, "dirk@oxleaf.test", FIXTURE_PASSWORD);

  await expect(page.getByRole("alert")).toContainText("The email or password is incorrect.");
  await expect(page).toHaveURL(/\/admin\/login$/);
});

test("AC-AUTH-04 the sixth wrong password within a minute is refused with 429", async ({
  page,
}) => {
  await page.goto("/admin/login");
  await page.getByLabel("Email").fill("eddie@oxleaf.test");
  const statuses: number[] = [];
  for (let attempt = 1; attempt <= 6; attempt += 1) {
    await page.getByLabel("Password").fill(`wrong-password-${attempt}`);
    const [response] = await Promise.all([
      page.waitForResponse((answer) => answer.url().endsWith("/admin/api/session/sign-in")),
      page.getByLabel("Password").press("Enter"),
    ]);
    statuses.push(response.status());
    await expect(page.getByLabel("Password")).toHaveValue("");
  }

  expect(statuses).toEqual([401, 401, 401, 401, 401, 429]);
  await expect(page.getByRole("alert")).toContainText(
    "Too many attempts. Try again in 60 seconds.",
  );
});

test("AC-AUTH-05 a signed-in user who opens the sign-in screen goes to the admin home", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/login");

  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/pages$/);
});

test("AC-AUTH-06 signing out lands on the sign-in screen and back never shows admin content", async ({
  page,
}) => {
  await loginAs(page, "ada");
  await page.goto("/admin/sites/demo-en/panels/pages");
  await page.getByRole("button", { name: "User menu, Ada Admin" }).click();
  await page.getByRole("menuitem", { name: "Sign out" }).click();

  await expect(page).toHaveURL(/\/admin\/login$/);
  await expect(page.getByRole("status")).toContainText("You're signed out.");
  await page.goBack();
  await expect(page).toHaveURL(/\/admin\/login/);
  expect(new URL(page.url()).pathname).toBe("/admin/login");
});

test("AC-AUTH-07 a reset request for an account sends one mail with a reset link", async ({
  page,
  request,
}) => {
  const link = await requestReset(page, request);

  expect(link).toMatch(/\/admin\/reset-password\//);
});

test("AC-AUTH-08 a reset request for an unknown address reads the same and sends nothing", async ({
  page,
  request,
}) => {
  await page.goto("/admin/forgot-password");
  await page.getByLabel("Email").fill("nobody@oxleaf.test");
  await page.getByRole("button", { name: "Send reset link" }).click();

  await expect(
    page.getByText(
      "If an account exists for nobody@oxleaf.test, we've sent a link to reset the password.",
    ),
  ).toBeVisible();
  expect((await mail(request)).filter((entry) => entry.to === "nobody@oxleaf.test")).toEqual([]);
  await expect(page.getByRole("link", { name: "Back to sign in" })).toHaveAttribute(
    "href",
    "/admin/login",
  );
});

test("AC-AUTH-09 the reset link sets a new password that signs in", async ({ page, request }) => {
  const link = await requestReset(page, request);
  await resetPassword(page, link);

  await expect(page).toHaveURL(/\/admin\/login$/);
  await expect(page.getByRole("status")).toContainText(
    "Password changed. Sign in with your new password.",
  );
  await signIn(page, "eddie@oxleaf.test", NEW_PASSWORD);
  await expect(page).toHaveURL(/\/admin\/sites\/demo-en\/panels\/pages$/);
  await expect(page.getByRole("button", { name: "User menu, Eddie Editor" })).toBeVisible();
});

test("AC-AUTH-10 a used reset link is invalid", async ({ page, request }) => {
  const link = await requestReset(page, request);
  await resetPassword(page, link);
  await expect(page).toHaveURL(/\/admin\/login$/);

  await page.goto(link);

  await expect(page.getByText("This reset link is invalid or has expired.")).toBeVisible();
  const again = page.getByRole("link", { name: "Request a new link" });
  await expect(again).toBeVisible();
  await expect(again).toHaveAttribute("href", "/admin/forgot-password");
});

test("AC-AUTH-11 a new password shorter than 12 characters is refused on the field", async ({
  page,
  request,
}) => {
  const link = await requestReset(page, request);
  await page.goto(link);
  await page.getByLabel("New password", { exact: true }).fill("short");
  await page.getByLabel("Confirm new password").fill("short");
  await page.getByRole("button", { name: "Change password" }).click();

  await expect(page.getByText("Use at least 12 characters.")).toBeVisible();
  await expect(page.getByLabel("New password", { exact: true })).toHaveAttribute(
    "aria-invalid",
    "true",
  );
});

test("AC-AUTH-12 an invited user sets a password and is signed in", async ({ page, request }) => {
  await actAs(request, "ada", "user_invite", {
    name: "New Person",
    email: "new@oxleaf.test",
    assignments: [{ role: "editor", scope: { site_group: "demo" }, panels: "all" }],
  });
  const sent = (await mail(request)).filter((entry) => entry.to === "new@oxleaf.test");
  expect(sent).toHaveLength(1);
  const link = sent[0]?.links.find((url) => url.includes("/admin/invitation/"));
  expect(link, "the mail holds an invitation link").toBeDefined();

  await page.goto(link ?? "");
  await expect(page.getByText("Set a password for new@oxleaf.test.")).toBeVisible();
  await page.getByLabel("New password", { exact: true }).fill(NEW_PASSWORD);
  await page.getByLabel("Confirm new password").fill(NEW_PASSWORD);
  await page.getByRole("button", { name: "Set password and sign in" }).click();

  await expect(page).toHaveURL(/\/admin\/sites\//);
  await expect(page.getByRole("button", { name: "User menu, New Person" })).toBeVisible();
});

test("AC-AUTH-13 an expired invitation says so", async ({ page, request }) => {
  await setAppClock(request, "2026-12-08T00:00:00Z");
  await page.goto(`/admin/invitation/#${FIXTURE_IVY_INVITATION_TOKEN}`);

  await expect(
    page.getByText("This invitation has expired. Ask an administrator to send a new one."),
  ).toBeVisible();
});

test.describe("in a Dutch browser", () => {
  test.use({ locale: "nl-NL" });

  test("AC-AUTH-14 the sign-in screen follows the browser's language", async ({ page }) => {
    await page.goto("/admin/login");

    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Inloggen bij Oxleaf");
    await expect(page.getByRole("button", { name: "Inloggen" })).toBeVisible();
    await expect(page.locator("html")).toHaveAttribute("lang", "nl");
  });
});

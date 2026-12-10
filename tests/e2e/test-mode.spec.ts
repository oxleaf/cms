import { expect, FIXTURE_PASSWORD, test } from "./fixture.ts";

test("AC-TEST-01 without test mode the reset endpoint answers 404 and changes nothing", async ({
  plainApp,
  playwright,
}) => {
  const api = await playwright.request.newContext({ baseURL: plainApp.baseURL });
  try {
    const origin = new URL(plainApp.baseURL).origin;
    // A client that is not a browser signs in without an Origin header; later calls carry the
    // admin origin with the session cookie.
    const signIn = await api.post("/admin/api/session/sign-in", {
      data: { email: "admin@oxleaf.test", password: FIXTURE_PASSWORD },
    });
    expect(signIn.status()).toBe(200);
    const rename = await api.post("/admin/api/actions/account_update", {
      data: { name: "Renamed before the reset" },
      headers: { Origin: origin },
    });
    expect(rename.status()).toBe(200);

    const reset = await api.post("/__oxleaf/test/reset");

    expect(reset.status()).toBe(404);
    // A reset would have restored the snapshot taken before the sign-in and the rename.
    const session = await api.post("/admin/api/reads/session_get", {
      data: {},
      headers: { Origin: origin },
    });
    expect(session.status()).toBe(200);
    const body = (await session.json()) as { data: { user: { name: string; email: string } } };
    expect(body.data.user.email).toBe("admin@oxleaf.test");
    expect(body.data.user.name).toBe("Renamed before the reset");
  } finally {
    await api.dispose();
  }
});

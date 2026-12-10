import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { createDataClient, type AdminData } from "../data/client";
import { DataContext } from "../data/context";
import { SessionContext, createSessionStore } from "../data/session";
import { fetchTransport } from "../data/transport";
import { ReauthHost } from "../app/ReauthHost";
import { LeafFormView } from "../form/LeafFormView";
import { setMessages, t } from "../i18n";
import english from "../i18n/locales/en.json";
import { FormProviders } from "../../tests/stubs/providers";
import { leafForm } from "../../tests/ux";
import { createReauth, type Reauth } from "./reauth";

beforeAll(() => {
  setMessages("en", english);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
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

interface Answer {
  status: number;
  text: string;
}

function answer(status: number, body: unknown): Answer {
  return { status, text: JSON.stringify(body) };
}

const UNAUTHENTICATED = answer(401, {
  error: { kind: "unauthenticated", message: "Sign in again." },
});

interface Sent {
  path: string;
  body: unknown;
  headers: Record<string, string>;
}

/**
 * A data client over the browser's transport with a stubbed `fetch` that answers each path from its
 * own queue (the last answer repeats), with the re-sign-in flow and a location stub.
 */
function setup(queues: Record<string, Answer[]>) {
  const sent: Sent[] = [];
  vi.stubGlobal("fetch", (path: string, init: RequestInit) => {
    sent.push({
      path,
      body: JSON.parse(typeof init.body === "string" ? init.body : "null"),
      headers: { ...(init.headers as Record<string, string>) },
    });
    const queue = queues[path];
    const next =
      queue === undefined || queue.length === 0
        ? answer(200, { data: {} })
        : ((queue.length > 1 ? queue.shift() : queue[0]) as Answer);
    return Promise.resolve(
      new Response(next.text, {
        status: next.status,
        headers: { "Content-Type": "application/json" },
      }),
    );
  });
  const transport = fetchTransport;
  const session = createSessionStore(ADA);
  const location = { assign: vi.fn() };
  let client: AdminData | null = null;
  const reauth: Reauth = createReauth({
    signIn: (input) =>
      client === null
        ? Promise.reject(new Error("no client"))
        : client.session("session_reauth", input),
    onSignedIn: (ctx) => {
      session.set(ctx as typeof ADA as never);
    },
    location,
  });
  client = createDataClient({ transport, reauth });
  const opened: number[] = [];
  reauth.subscribe(() => {
    const state = reauth.getState();
    if (state.open && opened.at(-1) !== state.opened) opened.push(state.opened);
  });
  return { sent, data: client, session, reauth, location, opened };
}

function renderHost(setupResult: ReturnType<typeof setup>) {
  return render(
    <DataContext.Provider value={setupResult.data}>
      <SessionContext.Provider value={setupResult.session}>
        <ReauthHost reauth={setupResult.reauth} />
      </SessionContext.Provider>
    </DataContext.Provider>,
  );
}

async function submitPassword(password = "secret-password") {
  const dialog = await screen.findByRole("dialog", { name: t("auth.session.title") });
  const input = await screen.findByLabelText(t("auth.password"));
  await userEvent.clear(input);
  await userEvent.type(input, password);
  await userEvent.click(screen.getByRole("button", { name: t("auth.signIn.submit") }));
  return dialog;
}

const UPDATE = { leaf: "l-1", site: "demo-en", base_version: 8, fields: { title: "A" } };

test("AC-ASTATE-01 a write that answers 401 waits for the dialog and is sent again after signing in", async () => {
  const env = setup({
    "/admin/api/actions/leaf_update": [UNAUTHENTICATED, answer(200, { data: { version: 9 } })],
    "/admin/api/session/reauth": [answer(200, { data: { ctx: ADA } })],
  });
  renderHost(env);

  const promise = env.data.dispatch("leaf_update", UPDATE);
  const dialog = await screen.findByRole("dialog", { name: t("auth.session.title") });
  expect(dialog.textContent).toContain("ada@oxleaf.test");
  expect(screen.getByText("ada@oxleaf.test").tagName).not.toBe("INPUT");
  await submitPassword();

  await expect(promise).resolves.toEqual({ version: 9 });
  expect(env.opened).toHaveLength(1);
  const reauths = env.sent.filter((call) => call.path === "/admin/api/session/reauth");
  expect(reauths).toHaveLength(1);
  expect(reauths[0]?.body).toMatchObject({ email: "ada@oxleaf.test" });
  const updates = env.sent.filter((call) => call.path === "/admin/api/actions/leaf_update");
  expect(updates).toHaveLength(2);
  expect(updates[1]?.body).toEqual(updates[0]?.body);
  const headerNames = Object.keys(updates[1]?.headers ?? {}).map((name) => name.toLowerCase());
  expect(headerNames).toContain("content-type");
  expect(headerNames).not.toContain("x-csrf-token");
  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: t("auth.session.title") })).toBeNull();
  });
});

test("AC-ASTATE-02 two calls that answer 401 share one dialog and are retried in the order they failed", async () => {
  const env = setup({
    "/admin/api/actions/leaf_update": [UNAUTHENTICATED, answer(200, { data: { version: 2 } })],
    "/admin/api/reads/leaf_search": [UNAUTHENTICATED, answer(200, { data: { items: [] } })],
    "/admin/api/session/reauth": [answer(200, { data: { ctx: ADA } })],
  });
  renderHost(env);

  const update = env.data.dispatch("leaf_update", UPDATE);
  await screen.findByRole("dialog", { name: t("auth.session.title") });
  const search = env.data.read("leaf_search", { site: "demo-en", q: "a" });
  await waitFor(() => {
    expect(env.sent.filter((call) => call.path.endsWith("leaf_search"))).toHaveLength(1);
  });
  expect(screen.getAllByRole("dialog")).toHaveLength(1);
  const before = env.sent.length;
  await submitPassword();

  await expect(update).resolves.toEqual({ version: 2 });
  await expect(search).resolves.toEqual({ items: [] });
  expect(env.opened).toHaveLength(1);
  expect(env.sent.filter((call) => call.path.endsWith("/reauth"))).toHaveLength(1);
  const retried = env.sent
    .slice(before)
    .filter((call) => !call.path.endsWith("/reauth"))
    .map((call) => call.path);
  expect(retried).toEqual(["/admin/api/actions/leaf_update", "/admin/api/reads/leaf_search"]);
});

test("AC-ASTATE-03 a wrong password, a throttle and a retry that fails again", async () => {
  const env = setup({
    "/admin/api/actions/leaf_update": [UNAUTHENTICATED],
    "/admin/api/session/reauth": [
      UNAUTHENTICATED,
      answer(429, {
        error: { kind: "rate_limited", message: "Slow down.", retry_after_seconds: 60 },
      }),
      answer(200, { data: { ctx: ADA } }),
    ],
  });
  renderHost(env);
  const promise = env.data.dispatch("leaf_update", UPDATE);
  const settled = promise.then(
    () => null,
    (error: unknown) => error,
  );

  const dialog = await submitPassword();
  expect(await screen.findByText(t("auth.invalid"))).toBeDefined();
  expect(dialog.isConnected).toBe(true);
  await submitPassword();
  expect(await screen.findByText(t("auth.throttled", { seconds: 60 }))).toBeDefined();
  expect(t("auth.throttled", { seconds: 60 })).toContain("60");
  await submitPassword();

  const error = (await settled) as { kind?: string } | null;
  expect(error?.kind).toBe("unauthenticated");
  await waitFor(() => {
    expect(screen.queryByRole("dialog", { name: t("auth.session.title") })).toBeNull();
  });
  expect(env.opened).toHaveLength(1);
  expect(env.reauth.getState().open).toBe(false);
});

test("AC-ASTATE-05 Sign out instead leaves for the sign-in screen and keeps the form untouched", async () => {
  const env = setup({ "/admin/api/actions/leaf_update": [UNAUTHENTICATED] });
  const form = leafForm("leaf.helloOxleaf@demo-en", { data: env.data, user: null });
  render(
    <FormProviders data={env.data}>
      <SessionContext.Provider value={env.session}>
        <LeafFormView
          form={form}
          title="Hello Oxleaf"
          readOnly={false}
          editShared
          groupName="Oxleaf Demo"
          leaf="x"
        />
        <ReauthHost reauth={env.reauth} />
      </SessionContext.Provider>
    </FormProviders>,
  );
  form.setValue("fields.title", "Hello Oxleaf, edited");
  const values = form.values;
  void form.saveNow();
  await screen.findByRole("dialog", { name: t("auth.session.title") });
  const sessionCalls = () => env.sent.filter((call) => call.path.startsWith("/admin/api/session/"));

  await userEvent.click(screen.getByRole("button", { name: t("auth.session.signOut") }));

  expect(env.location.assign).toHaveBeenCalledTimes(1);
  expect(env.location.assign).toHaveBeenCalledWith("/admin/login");
  expect(sessionCalls()).toEqual([]);
  expect(form.values).toBe(values);
  expect(form.values.fields["title"]).toBe("Hello Oxleaf, edited");
  form.destroy();
});

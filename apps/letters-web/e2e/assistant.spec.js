// The writing assistant of a page: a server holds the person's key and passes on what is asked. The AI service
// behind it is made up here.

import { expect, test } from "@playwright/test";

import { KEY, listed, says } from "./claude.js";
import { click, ready, rested, texts } from "./page.js";
import { opened, serve } from "./server.js";

const HELD = "/api/v1/assistant";
const CLAUDE = `${HELD}/anthropic`;
const REFUSED = { status: 401, body: { type: "error", error: { type: "authentication_error", message: "no" } } };

const PAPER = {
  format: 1,
  language: "en",
  blocks: [{ id: "p", type: "paragraph", content: [{ text: "The boats came in late." }] }],
};

/** A server whose browser holds `keys`, which it changes as a page asks. `works` is whether Claude takes them. */
const assisting = ({ keys = {}, works = true, off = false } = {}) => ({
  keys,
  answer: (method, path, body) => {
    if (path === "/api/v1/settings") return method === "GET" ? { body: {} } : { status: 204 };
    if (!path.startsWith(HELD)) return undefined;
    if (off) return { status: 403, body: { code: "forbidden", message: "The owner turned it off." } };
    if (path === HELD) return { body: { keys } };
    if (path === `${CLAUDE}/key`) {
      if (method === "PUT") keys.anthropic = JSON.parse(body).key.slice(-4);
      else delete keys.anthropic;
      return { status: 204 };
    }
    if (!works) return REFUSED;
    if (path === `${CLAUDE}/v1/models`) return { body: listed };
    if (path === `${CLAUDE}/v1/messages`) {
      return { body: says({ answer: "Shorter.", options: [{ paragraphs: ["The boats were late."] }] }) };
    }
    return undefined;
  },
});

const settings = async (page) => {
  await page.keyboard.press("ControlOrMeta+,");
  await click(page, "Assistant", "tab");
};

const asks = (asked) => asked.filter(({ path }) => path.startsWith(HELD)).map(({ method, path }) => `${method} ${path}`);
const switchedOn = (page, more = {}) =>
  page.addInitScript((kept) => Object.entries(kept).forEach(([key, value]) => localStorage.setItem(key, value)), {
    "letters.assistant": "on",
    ...more,
  });
const connected = (page) => page.getByRole("button", { name: "Disconnect", exact: true });

test("nothing is asked or fetched before the person connects a service, and then their key stays with the server", async ({ page }) => {
  const server = assisting();
  const [modules, told] = [[], []];
  page.on("request", async (request) => {
    if (request.url().includes("/assist")) modules.push(request.url());
    if (request.url().includes("/v1/messages")) told.push(await request.allHeaders());
  });
  const asked = await serve(page, opened(), server.answer, PAPER);
  await settings(page);
  await rested(page);
  expect(asks(asked)).toEqual([]);

  await click(page, "Writing assistant", "switch");
  await expect.poll(() => asks(asked)).toEqual([`GET ${HELD}`]);
  expect(modules.filter((url) => url.endsWith(".wasm"))).toEqual([]);
  await click(page, "Anthropic API key", "textbox");
  await page.keyboard.type(KEY);
  await page.keyboard.press("Enter");
  await expect(connected(page)).toBeAttached();
  expect(server.keys).toEqual({ anthropic: "4Zwk" });
  await page.keyboard.press("Escape");

  await page.keyboard.press("ControlOrMeta+a");
  await click(page, "Ask");
  await click(page, "More concise");
  await expect(page.getByText("Shorter.")).toBeAttached();
  // Pressing a version puts it on the page.
  await click(page, "The boats were late.");
  await expect.poll(() => texts(page)).toEqual(["The boats were late."]);

  expect(told).toHaveLength(1);
  expect(JSON.stringify(told)).not.toContain("sk-ant");
  const kept = await page.evaluate(() => JSON.stringify({ ...localStorage }) + document.cookie);
  expect(kept).not.toContain("4Zwk");
  expect(await page.evaluate(() => window.blocked)).toEqual([]);
});

test("a key that does not work is said so and is not kept", async ({ page }) => {
  const server = assisting({ works: false });
  await switchedOn(page);
  await serve(page, opened(), server.answer, PAPER);
  await settings(page);
  await click(page, "Anthropic API key", "textbox");
  await page.keyboard.type(KEY);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert", { name: /did not accept this key/ })).toBeAttached();
  await expect.poll(() => server.keys).toEqual({});
});

test("a service that was connected before is there again, and one let go of is gone in every tab", async ({ page, context }) => {
  const server = assisting({ keys: { anthropic: "4Zwk" } });
  await switchedOn(page);
  await serve(page, opened(), server.answer, PAPER);
  const other = await context.newPage();
  await serve(other, opened(), server.answer, PAPER);
  for (const tab of [page, other]) {
    await tab.bringToFront();
    await settings(tab);
    await expect(connected(tab)).toBeAttached();
  }

  await click(other, "Disconnect");
  await expect.poll(() => server.keys).toEqual({});
  await expect(connected(page)).not.toBeAttached();
});

test("signing in at OpenRouter happens in another tab, and this one goes on when it is through", async ({ page, context }) => {
  const server = assisting();
  await switchedOn(page, { "letters.assistant.service": "openrouter" });
  await context.route("**/auth/openrouter", (route) => route.fulfill({ contentType: "text/html", body: "OpenRouter" }));
  const model = { id: "anthropic/claude-sonnet-9", name: "Claude Sonnet 9", created: 1, context_length: 1_000_000 };
  const router = (method, path, body) => {
    if (path === `${HELD}/openrouter/v1/key`) return { body: { data: { label: "Letters" } } };
    if (path === `${HELD}/openrouter/v1/models`) return { body: { data: [{ ...model, supported_parameters: ["tools", "structured_outputs"] }] } };
    return server.answer(method, path, body);
  };
  await serve(page, opened(), router, PAPER);
  await settings(page);
  const tab = context.waitForEvent("page");
  await click(page, "Sign in with OpenRouter");
  expect(new URL((await tab).url()).pathname).toBe("/auth/openrouter");
  await expect(page.getByText("Waiting for OpenRouter")).toBeAttached();

  server.keys.openrouter = "9xYz";
  await expect(connected(page)).toBeAttached({ timeout: 10_000 });
});

test("a server whose owner switched it off has none, and Settings says so", async ({ page }) => {
  await switchedOn(page);
  const asked = await serve(page, opened({ assistant: false }), assisting({ off: true }).answer, PAPER);
  await settings(page);
  await expect(page.getByText(/^Off on localhost/)).toBeAttached();
  await expect(page.getByRole("switch", { name: "Writing assistant" })).not.toBeAttached();
  expect(asks(asked)).toEqual([]);
});

test("a page of no server has none, nor has a visitor", async ({ page }) => {
  await switchedOn(page);
  const none = async () => {
    await page.keyboard.press("ControlOrMeta+,");
    await expect(page.getByRole("tab", { name: "Writing" })).toBeAttached();
    await expect(page.getByRole("tab", { name: "Assistant" })).not.toBeAttached();
  };
  await ready(page);
  await none();
  const visitor = { code: "signed_out", message: "Sign in first." };
  const asked = await serve(page, opened({ by_link: true }), (_, path) => (path === "/api/v1/settings" ? { status: 401, body: visitor } : undefined), PAPER);
  await none();
  expect(asks(asked)).toEqual([]);
});

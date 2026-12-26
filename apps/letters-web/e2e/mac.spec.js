// The keys of a Mac, which one build must tell from the others when it runs. Firefox says AltGraph is held
// whenever Option is, so the presses here are reported the way each browser on a Mac reports them.

import { expect, test } from "@playwright/test";

import { ready, texts } from "./page.js";

const last = async (page) => (await texts(page)).at(-1);
/** Presses `key` on the hidden input with Option or Cmd held, as a Mac's browser reports it. */
const press = (page, key, held, altGraph) =>
  page.locator("textarea").evaluate(
    (input, init) => input.dispatchEvent(new KeyboardEvent("keydown", { ...init, bubbles: true, cancelable: true })),
    { key, code: key, ...held, modifierAltGraph: altGraph && !!held.altKey },
  );

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(Navigator.prototype, "platform", { get: () => "MacIntel" }));
  await ready(page);
});

for (const altGraph of [false, true]) {
  const how = altGraph ? "Option reported as AltGraph" : "Option reported as Alt";

  test(`Option moves, selects and deletes by word (${how})`, async ({ page }) => {
    await page.keyboard.type("One two three");
    await press(page, "Backspace", { altKey: true }, altGraph);
    await expect.poll(() => last(page)).toBe("One two ");
    await press(page, "ArrowLeft", { altKey: true }, altGraph);
    await page.keyboard.type("x");
    await expect.poll(() => last(page)).toBe("One xtwo ");
    await press(page, "Delete", { altKey: true }, altGraph);
    await expect.poll(() => last(page)).toBe("One x ");
    await press(page, "ArrowLeft", { altKey: true, shiftKey: true }, altGraph);
    await page.keyboard.type("y");
    await expect.poll(() => last(page)).toBe("One y ");
  });

  test(`Cmd moves and deletes by line (${how})`, async ({ page }) => {
    await page.keyboard.type("One two three");
    await press(page, "ArrowLeft", { metaKey: true }, altGraph);
    await page.keyboard.type("x");
    await expect.poll(() => last(page)).toBe("xOne two three");
    await press(page, "ArrowRight", { metaKey: true }, altGraph);
    await press(page, "Backspace", { metaKey: true }, altGraph);
    await expect.poll(() => last(page)).toBe("");
  });
}

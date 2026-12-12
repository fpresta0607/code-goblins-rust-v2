import assert from "node:assert/strict";
import { chromium, expect } from "@playwright/test";
import { createFixtureController, origin } from "./fixture-controller.mjs";

const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
try {
  for (const theme of ["light", "dark"]) {
    const page = await browser.newPage({ viewport: { width: 1100, height: 800 }, serviceWorkers: "block" });
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    const fixture = createFixtureController();
    fixture.permissions = [];
    fixture.question.answer = { kind: "skip" };
    await fixture.install(page);
    const accounting = { turns: 7, slow: 3, stalled: 1, tools: 8, tool_errors: 2, costs_micros: { USD: 1750000, EUR: 2000000 }, unknown_costs: 4 };
    await page.route((url) => url.pathname === "/v2/usage", (route) =>
      route.fulfill({ json: { month: new Date().toISOString().slice(0, 7), plans: [], keys: [], turn_accounting: accounting } }),
    );
    await page.route((url) => url.pathname === "/v2/usage/contexts", (route) => route.fulfill({ json: { contexts: [] } }));
    await page.goto(origin);
    await page.evaluate((value) => document.documentElement.setAttribute("data-theme", value), theme);
    await page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Search", exact: true }).click();
    await page.getByRole("region", { name: "New tile", exact: true }).getByRole("button", { name: "Usage", exact: true }).click();
    const group = page.getByRole("group", { name: "Agent turns this month" });
    for (const line of ["7turns", "3over 2 minutes", "1stalled", "25%tool error rate", "Known turn cost $1.75", "Known turn cost \u20ac2", "Cost unavailable for 4 turns"]) {
      await expect(group).toContainText(line);
    }
    assert.equal(await group.evaluate((node) => node.scrollWidth > node.clientWidth), false);
    assert.deepEqual(errors, []);
    await page.close();
  }
} finally {
  await browser.close();
}

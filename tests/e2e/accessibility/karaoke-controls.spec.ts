import type { Locator, Page } from "@playwright/test";
import { E2E_MOCK_DATA } from "@/mock/tauri-mock-data";
import { createTauriMockScript } from "../fixtures/tauri-mock";
import AxeBuilder from "@axe-core/playwright";
import { expect, test, WCAG_AA_TAGS } from "./fixtures/accessibility-test";

async function tabTo(page: Page, target: Locator) {
  await expect(target).toBeVisible();
  // Move toward the target so focus never wraps through the page and closes
  // popovers that dismiss on focus loss.
  const backward = await target.evaluate(
    (el) =>
      !!document.activeElement &&
      document.activeElement !== document.body &&
      !!(
        document.activeElement.compareDocumentPosition(el) &
        Node.DOCUMENT_POSITION_PRECEDING
      ),
  );
  for (let i = 0; i < 120; i++) {
    if (await target.evaluate((el) => el === document.activeElement)) return;
    await page.keyboard.press(backward ? "Shift+Tab" : "Tab");
  }
  throw new Error(
    `Control is not reachable by Tab: ${await target.ariaSnapshot()}`,
  );
}

async function activate(page: Page, target: Locator) {
  await tabTo(page, target);
  await page.keyboard.press("Enter");
}

test.beforeEach(async ({ page }) => {
  await page.addInitScript(
    createTauriMockScript({ ...E2E_MOCK_DATA, multiStemSource: true }),
  );
});

test("keyboard journey installs a QR source and reaches karaoke controls through catalog and queue", async ({
  page,
  a11y,
}, testInfo) => {
  test.setTimeout(90000);
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto("/");
  await activate(
    page,
    page.getByRole("button", { name: "Settings", exact: true }),
  );
  const preferences = page.getByRole("dialog", { name: "Preferences" });
  await expect
    .poll(() =>
      preferences.evaluate((el) => el.contains(document.activeElement)),
    )
    .toBe(true);
  await tabTo(
    page,
    preferences.getByRole("tab", { name: "Library", exact: true }),
  );
  await page.keyboard.press("ArrowDown");
  await expect(
    preferences.getByRole("tab", { name: "Online Sources" }),
  ).toHaveAttribute("aria-selected", "true");
  const installedTab = preferences.getByRole("tab", { name: /^Installed/ });
  await tabTo(page, installedTab);
  await page.keyboard.press("ArrowRight");
  const source = preferences.getByRole("article", {
    name: "Plugin Library",
    exact: true,
  });
  await activate(
    page,
    source.getByRole("button", { name: "Install", exact: true }),
  );
  const install = page.getByRole("dialog", { name: "Install Plugin Library" });
  await expect
    .poll(() => install.evaluate((el) => el.contains(document.activeElement)))
    .toBe(true);
  await activate(
    page,
    install.getByRole("button", { name: "Install package" }),
  );
  await expect(install).toBeHidden();
  await tabTo(
    page,
    preferences.getByRole("tab", { name: "Discover", exact: true }),
  );
  await page.keyboard.press("ArrowLeft");
  const installed = preferences.getByRole("article", {
    name: "Plugin Library",
    exact: true,
  });
  await expect(installed).toContainText("Ready");
  await a11y.axeCheck();
  await activate(
    page,
    installed.getByRole("button", { name: "Sign in", exact: true }),
  );
  const browser = page.getByTestId("streaming-browser");
  await expect(
    browser.getByText("Scan the UI-only demo code").first(),
  ).toBeVisible();
  await activate(
    page,
    browser.getByRole("button", { name: "Cancel", exact: true }).first(),
  );
  await expect(browser.getByText("Scan the UI-only demo code")).toHaveCount(0);
  await activate(
    page,
    browser.getByRole("button", { name: "Sign in", exact: true }).first(),
  );
  await expect(browser.getByText("Demo Listener").first()).toBeVisible({
    timeout: 10000,
  });
  const favorites = browser.getByRole("tab", {
    name: "Liked songs",
    exact: true,
  });
  await tabTo(
    page,
    browser.getByRole("tab", { name: "Playlists", exact: true }),
  );
  await page.keyboard.press("Home");
  await expect(favorites).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(
    browser.getByRole("tab", { name: "Playlists", exact: true }),
  ).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  const search = browser.getByRole("textbox", { name: "Search source songs" });
  await tabTo(page, search);
  await page.keyboard.type("Track");
  await page.keyboard.press("Enter");
  const rows = browser.getByTestId("streaming-track-row");
  await expect(rows).toHaveCount(2);
  await activate(page, rows.first());
  await expect(
    page.getByRole("button", { name: "Pause", exact: true }),
  ).toBeVisible();
  const queue = page.getByRole("button", { name: /^Queue/ });
  await activate(page, queue);
  await expect(
    page.getByText("Plugin Library: Second Track").last(),
  ).toBeVisible();
  await activate(page, queue);
  const sound = page.getByRole("button", {
    name: "Sound controls",
    exact: true,
  });
  await activate(page, sound);
  const sliders = page.locator("[data-preview-stem] input");
  await expect(sliders).toHaveCount(4);
  const stemRows = page.locator("[data-preview-stem]");
  for (const row of await stemRows.all()) {
    const mute = row.getByRole("button");
    await tabTo(page, mute);
    await page.keyboard.press("Space");
    await expect(mute).toHaveAttribute("aria-pressed", "true");
    await page.keyboard.press("Enter");
    await expect(mute).toHaveAttribute("aria-pressed", "false");
    const slider = row.getByRole("slider");
    await tabTo(page, slider);
    await page.keyboard.press("Home");
    await expect(slider).toHaveValue("0");
    await page.keyboard.press("End");
    await expect(slider).toHaveValue("100");
    await page.keyboard.press("ArrowLeft");
    await expect(slider).toHaveValue("99");
    await page.keyboard.press("ArrowRight");
    await expect(slider).toHaveValue("100");
  }
  await activate(
    page,
    page.getByRole("button", { name: "Increase pitch", exact: true }),
  );
  await expect(
    page.getByRole("group", { name: "Pitch", exact: true }),
  ).toContainText("+1 st");
  await activate(
    page,
    page.getByRole("button", { name: "Decrease tempo", exact: true }),
  );
  await expect(
    page.getByRole("group", { name: "Tempo", exact: true }),
  ).toContainText("0.95x");
  await a11y.axeForThemes();
  await page.screenshot({
    path: testInfo.outputPath("keyboard-sound-controls.png"),
  });
  await activate(
    page,
    page.getByRole("button", { name: "Reset pitch", exact: true }),
  );
  await activate(
    page,
    page.getByRole("button", { name: "Reset tempo", exact: true }),
  );
  await page.keyboard.press("Escape");
  await expect(sound).toBeFocused();
  await expect(sound).toHaveAttribute("aria-expanded", "false");
  const seek = page.getByRole("slider", { name: "Seek", exact: true });
  await tabTo(page, seek);
  await page.keyboard.press("Home");
  await page.keyboard.press("ArrowRight");
  await expect
    .poll(async () => Number(await seek.getAttribute("aria-valuenow")))
    .toBeGreaterThanOrEqual(5000);
  expect(errors).toEqual([]);
});

test("pointer controls follow exact channels, bounds, track resets, and source-time lyrics", async ({
  page,
  a11y,
  tauriMock,
}, testInfo) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto("/");
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const preferences = page.getByRole("dialog", { name: "Preferences" });
  await preferences.getByRole("tab", { name: "Online Sources" }).click();
  await preferences.getByRole("tab", { name: "Discover", exact: true }).click();
  const card = preferences.getByRole("article", {
    name: "Plugin Library",
    exact: true,
  });
  await card.getByRole("button", { name: "Install", exact: true }).click();
  await page
    .getByRole("dialog", { name: "Install Plugin Library" })
    .getByRole("button", { name: "Install package" })
    .click();
  await page.keyboard.press("Escape");
  await page
    .getByRole("button", { name: "Plugin Library", exact: true })
    .click();
  const browser = page.getByTestId("streaming-browser");
  const search = browser.getByRole("textbox", { name: "Search source songs" });
  await search.fill("Track");
  await search.press("Enter");
  await browser.getByTestId("streaming-track-row").first().dblclick();
  const sound = page.getByRole("button", {
    name: "Sound controls",
    exact: true,
  });
  await sound.click();
  await expect(page.locator("[data-preview-stem] input")).toHaveCount(4);
  const lead = page.getByRole("slider", {
    name: "Lead vocal (Alex)",
    exact: true,
  });
  const box = (await lead.boundingBox())!;
  await page.mouse.click(box.x + box.width * 0.4, box.y + box.height / 2);
  await expect
    .poll(async () => Number(await lead.inputValue()))
    .toBeLessThan(100);
  await page
    .getByRole("button", { name: "Mute Lead vocal (Alex)", exact: true })
    .click();
  await expect(
    page.getByRole("button", { name: "Unmute Lead vocal (Alex)", exact: true }),
  ).toHaveAttribute("aria-pressed", "true");
  const pitchUp = page.getByRole("button", {
    name: "Increase pitch",
    exact: true,
  });
  for (let i = 0; i < 6; i++) await pitchUp.click();
  await expect(pitchUp).toBeDisabled();
  for (let i = 0; i < 12; i++)
    await page
      .getByRole("button", { name: "Decrease pitch", exact: true })
      .click();
  await expect(
    page.getByRole("button", { name: "Decrease pitch", exact: true }),
  ).toBeDisabled();
  for (let i = 0; i < 10; i++)
    await page
      .getByRole("button", { name: "Decrease tempo", exact: true })
      .click();
  await expect(
    page.getByRole("button", { name: "Decrease tempo", exact: true }),
  ).toBeDisabled();
  for (let i = 0; i < 20; i++)
    await page
      .getByRole("button", { name: "Increase tempo", exact: true })
      .click();
  await expect(
    page.getByRole("button", { name: "Increase tempo", exact: true }),
  ).toBeDisabled();
  await page.getByRole("button", { name: "Reset pitch", exact: true }).click();
  await page.getByRole("button", { name: "Reset tempo", exact: true }).click();
  await page
    .getByRole("button", { name: "Increase tempo", exact: true })
    .click();
  await page.keyboard.press("Escape");
  const seek = page.getByRole("slider", { name: "Seek", exact: true });
  await seek.focus();
  await seek.press("Home");
  await seek.press("ArrowRight");
  await seek.press("ArrowRight");
  await expect
    .poll(async () =>
      Number((await tauriMock.getPlaybackSnapshot()).position_ms),
    )
    .toBeGreaterThanOrEqual(10000);
  await page.getByRole("button", { name: /^All Tracks/ }).click();
  await tauriMock.setPlaybackSnapshot({
    is_playing: false,
    state: "paused",
    position_ms: 12000,
  });
  await page.getByTestId("lyrics-scroll-viewport").hover();
  await page
    .getByRole("button", { name: "Romanized lyrics", exact: true })
    .click();
  const centerToggle = page.getByRole("button", {
    name: "Switch to left-aligned lyrics",
    exact: true,
  });
  if (await centerToggle.isVisible()) await centerToggle.click();
  await expect(page.locator('[data-singer-slot="Singer1"]').first()).toHaveText(
    "Alex",
  );
  await expect(page.locator('[data-singer-slot="Singer2"]').first()).toHaveText(
    "Sam",
  );
  await expect(page.locator('[data-singer-slot="Group"]').first()).toHaveText(
    "Both",
  );
  await expect(
    page
      .locator('[data-lyrics-line-index="1"] [data-karaoke-fill="true"]')
      .first(),
  ).toBeVisible();
  await expect(
    page.locator('[data-lyrics-line-index="0"] [data-karaoke-fill="true"]'),
  ).toHaveCount(0);
  const activeLine = page.locator('[data-lyrics-line-index="1"]');
  await expect(activeLine.locator("[data-singer-slot]")).toHaveText("Sam");
  await expect(activeLine.locator("[data-lyrics-bg]")).toBeVisible();
  await expect(activeLine.locator("[data-lyrics-bg]")).toHaveText("(harmony)");
  await expect(activeLine.locator("[data-lyrics-roman]")).toHaveText(
    "hakkiri kotaete",
  );
  await expect(activeLine.locator("[data-lyrics-roman]")).toBeVisible();
  await expect
    .poll(() =>
      activeLine
        .locator("[data-karaoke-fill]")
        .first()
        .evaluate((el) => {
          const style = getComputedStyle(el);
          return style.maskImage !== "none" && style.maskPosition !== "0% 0%";
        }),
    )
    .toBe(true);
  const layout = await activeLine.evaluate((el) => {
    const main = el.querySelector<HTMLElement>("[data-karaoke-line]")!;
    const roman = el.querySelector<HTMLElement>("[data-lyrics-roman]")!;
    const badge = el.querySelector<HTMLElement>("[data-singer-slot]")!;
    function baseline(container: HTMLElement) {
      const marker = document.createElement("span");
      marker.style.cssText =
        "display:inline-block;width:0;height:0;vertical-align:baseline";
      container.prepend(marker);
      const y = marker.getBoundingClientRect().y;
      marker.remove();
      return y;
    }
    return {
      mainBaseline: baseline(main),
      romanBaseline: baseline(roman),
      badgeBottom: badge.getBoundingClientRect().bottom,
      mainTop: main.getBoundingClientRect().top,
      romanTop: roman.getBoundingClientRect().top,
      mainRight: main.getBoundingClientRect().right,
      romanLeft: roman.getBoundingClientRect().left,
      badgeColumn: getComputedStyle(badge).gridColumn,
    };
  });
  expect(Math.abs(layout.mainBaseline - layout.romanBaseline)).toBeLessThan(1);
  expect(layout.badgeBottom).toBeLessThan(layout.mainTop);
  expect(layout.badgeBottom).toBeLessThan(layout.romanTop);
  expect(layout.romanLeft).toBeGreaterThan(layout.mainRight);
  expect(layout.badgeColumn).toBe("1 / -1");
  await testInfo.attach("duet-baseline-layout", {
    body: JSON.stringify(layout),
    contentType: "application/json",
  });
  // Scope to the lyrics this flow changes. Dimmed past and future lines use
  // existing product color tokens; badges and the active line must pass.
  await a11y.disableTransitions();
  for (const theme of ["dark", "light"] as const) {
    await a11y.setTheme(theme);
    const results = await new AxeBuilder({ page })
      .withTags(WCAG_AA_TAGS)
      .include('[data-lyrics-viewport="true"]')
      .exclude(".text-\\[var\\(--color-lyrics-past\\)\\]")
      .exclude(".text-\\[var\\(--color-lyrics-future\\)\\]")
      .analyze();
    expect(
      results.violations.filter((v) =>
        ["serious", "critical"].includes(v.impact ?? ""),
      ),
    ).toEqual([]);
    await testInfo.attach(`duet-axe-${theme}`, {
      body: JSON.stringify({
        theme,
        violations: results.violations,
        passes: results.passes.length,
      }),
      contentType: "application/json",
    });
    await page.screenshot({
      path: testInfo.outputPath(`duet-lyrics-${theme}.png`),
    });
  }
  await a11y.setTheme("dark");
  await page.screenshot({ path: testInfo.outputPath("duet-lyrics.png") });
  expect((await tauriMock.getPlaybackSnapshot()).tempo_rate).toBe(1.05);

  // The queued second track has only accompaniment and one lead vocal, and a
  // new track resets pitch and tempo.
  await page.getByRole("button", { name: "Next", exact: true }).click();
  await expect
    .poll(async () => (await tauriMock.getPlaybackSnapshot()).song_id)
    .toBe("stream:demo-plugin:2");
  await sound.click();
  await expect(page.locator("[data-preview-stem] input")).toHaveCount(2);
  await expect(
    page.getByRole("slider", { name: "Backing vocals" }),
  ).toHaveCount(0);
  await expect(page.getByRole("group", { name: "Pitch" })).toContainText(
    "0 st",
  );
  await expect(page.getByRole("group", { name: "Tempo" })).toContainText(
    "1.00x",
  );
  expect(errors).toEqual([]);
});

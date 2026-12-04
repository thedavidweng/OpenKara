import type { Locator, Page, TestInfo } from "@playwright/test";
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
  await expectVisibleFocus(target);
  await page.keyboard.press("Enter");
}

async function expectVisibleFocus(target: Locator) {
  await expect(target).toBeFocused();
  await expect
    .poll(() =>
      target.evaluate((el) => {
        const style = getComputedStyle(el);
        return style.outlineStyle !== "none" || style.boxShadow !== "none";
      }),
    )
    .toBe(true);
}

async function focusEvidence(
  page: Page,
  target: Locator,
  testInfo: TestInfo,
  name: string,
) {
  await expectVisibleFocus(target);
  const path = testInfo.outputPath(`keyboard-${name}.png`);
  await page.screenshot({
    path,
    mask: [
      page.locator('[data-testid="streaming-browser"] [role="status"] svg'),
    ],
  });
  await testInfo.attach(`keyboard-${name}`, { path, contentType: "image/png" });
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
  await activate(page, installed.getByRole("button", { name: /More actions/ }));
  await page.keyboard.press("Home");
  const disable = page.getByRole("menuitem", { name: "Disable", exact: true });
  await expect(disable).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(installed).toContainText("Disabled");
  const enable = installed.getByRole("button", { name: "Enable", exact: true });
  await tabTo(page, enable);
  await focusEvidence(page, enable, testInfo, "01-settings-enable");
  await page.keyboard.press("Enter");
  await expect(installed).toContainText("Ready");
  await test.step("Online Sources has zero axe violations", () =>
    a11y.axeCheck());
  await activate(
    page,
    installed.getByRole("button", { name: "Sign in", exact: true }),
  );
  const browser = page.getByTestId("streaming-browser");
  await expect(
    browser.getByText("Scan the UI-only demo code").first(),
  ).toBeVisible();
  const cancelSignIn = browser
    .getByRole("button", { name: "Cancel", exact: true })
    .first();
  await tabTo(page, cancelSignIn);
  await focusEvidence(page, cancelSignIn, testInfo, "02-catalog-qr-cancel");
  await activate(page, cancelSignIn);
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
  const search = browser.getByRole("textbox", { name: "Search source songs" });
  await tabTo(page, search);
  await expectVisibleFocus(search);
  await page.keyboard.type("Track");
  await page.keyboard.press("Enter");
  const results = browser.getByRole("tab", {
    name: "Search results",
    exact: true,
  });
  const playlists = browser.getByRole("tab", {
    name: "Playlists",
    exact: true,
  });
  await tabTo(page, results);
  await page.keyboard.press("Home");
  await expect(favorites).toHaveAttribute("aria-selected", "true");
  const likedPanel = browser.getByRole("tabpanel", {
    name: "Liked songs",
    exact: true,
  });
  await expect(likedPanel.getByTestId("streaming-track-row")).toHaveCount(2);
  await focusEvidence(page, favorites, testInfo, "03-catalog-favorites");
  await page.keyboard.press("ArrowRight");
  await expect(playlists).toHaveAttribute("aria-selected", "true");
  const playlistPanel = browser.getByRole("tabpanel", {
    name: "Playlists",
    exact: true,
  });
  await expect(
    playlistPanel.getByRole("button", { name: /Shared playlist/ }),
  ).toBeVisible();
  await focusEvidence(page, playlists, testInfo, "04-catalog-playlists");
  await page.keyboard.press("ArrowRight");
  await expect(results).toHaveAttribute("aria-selected", "true");
  const resultPanel = browser.getByRole("tabpanel", {
    name: "Search results",
    exact: true,
  });
  const rows = resultPanel.getByTestId("streaming-track-row");
  await expect(rows).toHaveCount(2);
  await focusEvidence(page, results, testInfo, "05-catalog-search");
  await test.step("StreamingBrowser has zero axe violations", () =>
    a11y.axeCheck());
  await tabTo(page, rows.first());
  await focusEvidence(
    page,
    rows.first(),
    testInfo,
    "06-catalog-play-and-queue",
  );
  // Enter plays this track and queues the following playable track.
  await activate(page, rows.first());
  await expect(
    page.getByRole("button", { name: "Pause", exact: true }),
  ).toBeVisible();
  const queue = page.getByRole("button", { name: /^Queue/ });
  await expect(queue).toHaveAccessibleName("Queue 1");
  await activate(page, queue);
  await expect(queue).toHaveAttribute("aria-pressed", "true");
  const queuePanel = page.getByTestId("queue-panel");
  await expect(
    queuePanel.getByText("Plugin Library: Second Track", { exact: true }),
  ).toBeVisible();
  const queuedItem = queuePanel.getByRole("button", {
    name: "Reorder Plugin Library: Second Track",
    exact: true,
  });
  await tabTo(page, queuedItem);
  await focusEvidence(page, queuedItem, testInfo, "07-queue-item");
  await test.step("Queue has zero axe violations", () => a11y.axeCheck());
  await activate(page, queue);
  await expect(queuePanel).toBeHidden();
  await expectVisibleFocus(queue);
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
    await expectVisibleFocus(mute);
    await page.keyboard.press("Space");
    await expect(mute).toHaveAttribute("aria-pressed", "true");
    await page.keyboard.press("Enter");
    await expect(mute).toHaveAttribute("aria-pressed", "false");
    const slider = row.getByRole("slider");
    await tabTo(page, slider);
    await expectVisibleFocus(slider);
    await page.keyboard.press("Home");
    await expect(slider).toHaveValue("0");
    await page.keyboard.press("End");
    await expect(slider).toHaveValue("100");
    await page.keyboard.press("ArrowLeft");
    await expect(slider).toHaveValue("99");
    await page.keyboard.press("ArrowRight");
    await expect(slider).toHaveValue("100");
  }
  await focusEvidence(
    page,
    stemRows.last().getByRole("slider"),
    testInfo,
    "08-player-stems",
  );
  await test.step("Stem controls have zero axe violations in both themes", () =>
    a11y.axeForThemes());
  await page.keyboard.press("Escape");
  await expect(sound).toBeFocused();
  await expect(sound).toHaveAttribute("aria-expanded", "false");
  const keyTempo = page.locator('[data-playback-action="key-tempo"]');
  await expect(keyTempo).toHaveAccessibleName("Key 0 st, tempo 1.00×");
  await expect(keyTempo).toHaveAttribute("aria-haspopup", "dialog");
  await activate(page, keyTempo);
  await expect(keyTempo).toHaveAttribute("aria-expanded", "true");
  const key = page.getByRole("group", { name: "Key", exact: true });
  const tempo = page.getByRole("group", { name: "Tempo", exact: true });
  await expect(
    key.getByRole("button", { name: "Reset key", exact: true }),
  ).toBeDisabled();
  await activate(
    page,
    key.getByRole("button", { name: "Lower key", exact: true }),
  );
  await expect(key).toContainText("−1 st");
  await activate(
    page,
    page.getByRole("button", { name: "Raise key", exact: true }),
  );
  await expect(key).toContainText("0 st");
  await page.keyboard.press("Space");
  await expect(key).toContainText("+1 st");
  await expect(keyTempo).toHaveAccessibleName("Key +1 st, tempo 1.00×");
  await expect(keyTempo).toHaveText("+1");
  await expect(keyTempo).toHaveAttribute("data-modified", "true");
  const resetKey = key.getByRole("button", { name: "Reset key", exact: true });
  await activate(page, resetKey);
  await expect(key).toContainText("0 st");
  // The reset stays focusable once it has nothing left to reset.
  await expect(resetKey).toBeFocused();
  await expect(resetKey).toBeDisabled();
  await activate(
    page,
    page.getByRole("button", { name: "Decrease tempo", exact: true }),
  );
  await expect(tempo).toContainText("0.95×");
  await activate(
    page,
    tempo.getByRole("button", { name: "Increase tempo", exact: true }),
  );
  await expect(tempo).toContainText("1.00×");
  await page.keyboard.press("Enter");
  await expect(tempo).toContainText("1.05×");
  await expect(keyTempo).toHaveText("1.05×");
  await activate(
    page,
    page.getByRole("button", { name: "Reset tempo", exact: true }),
  );
  await expect(tempo).toContainText("1.00×");
  await expect(keyTempo).not.toHaveAttribute("data-modified", "true");
  await focusEvidence(
    page,
    tempo.getByRole("button", { name: "Reset tempo", exact: true }),
    testInfo,
    "09-player-key-tempo-reset",
  );
  await test.step("Key and tempo controls have zero axe violations in both themes", () =>
    a11y.axeForThemes());
  await page.keyboard.press("Escape");
  await expect(keyTempo).toBeFocused();
  await expect(keyTempo).toHaveAttribute("aria-expanded", "false");
  const seek = page.getByRole("slider", { name: "Seek", exact: true });
  await tabTo(page, seek);
  await expectVisibleFocus(seek);
  await page.keyboard.press("Home");
  await page.keyboard.press("ArrowRight");
  await expect
    .poll(async () => Number(await seek.getAttribute("aria-valuenow")))
    .toBeGreaterThanOrEqual(5000);
  await focusEvidence(page, seek, testInfo, "10-player-seek");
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
  const keyTempo = page.locator('[data-playback-action="key-tempo"]');
  await keyTempo.click();
  await expect(
    page.getByRole("dialog", { name: "Sound controls" }),
  ).toBeHidden();
  const pitchUp = page.getByRole("button", {
    name: "Raise key",
    exact: true,
  });
  for (let i = 0; i < 6; i++) await pitchUp.click();
  await expect(pitchUp).toBeDisabled();
  for (let i = 0; i < 12; i++)
    await page.getByRole("button", { name: "Lower key", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "Lower key", exact: true }),
  ).toBeDisabled();
  await expect(keyTempo).toHaveText("−6");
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
  await page.getByRole("button", { name: "Reset key", exact: true }).click();
  await page.getByRole("button", { name: "Reset tempo", exact: true }).click();
  await expect(keyTempo).toHaveText("");
  await page
    .getByRole("button", { name: "Increase tempo", exact: true })
    .click();
  await page.getByRole("button", { name: "Raise key", exact: true }).click();
  await expect(keyTempo).toHaveText("+1 · 1.05×");
  await a11y.disableTransitions();
  await page.mouse.move(0, 0);
  for (const theme of ["dark", "light"] as const) {
    await a11y.setTheme(theme);
    await page.screenshot({
      path: testInfo.outputPath(`key-tempo-${theme}.png`),
    });
  }
  await a11y.setTheme("dark");
  await page.getByRole("button", { name: "Lower key", exact: true }).click();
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
  await expect(keyTempo).toHaveText("1.05×");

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
  await page.mouse.move(0, 0);
  for (const theme of ["light", "dark"] as const) {
    await a11y.setTheme(theme);
    await page.screenshot({
      path: testInfo.outputPath(`two-stem-controls-${theme}.png`),
    });
  }
  await expect(keyTempo).toHaveAccessibleName("Key 0 st, tempo 1.00×");
  await expect(keyTempo).toHaveText("");
  expect(errors).toEqual([]);
});

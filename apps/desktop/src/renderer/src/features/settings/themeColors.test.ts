/** @vitest-environment jsdom */

import { describe, expect, it } from "vitest";

import {
  ACCENT_CSS_PROPERTIES,
  BACKGROUND_CSS_PROPERTIES,
  THEME_PRESETS,
  applyAppearanceTheme,
  computeAccessiblePrimaryButton,
  contrastRatio,
  deriveAccentVariables,
  deriveBackgroundVariables,
  isLightColor,
  isThemePresetActive,
  resolveEffectiveTheme
} from "./themeColors";

describe("themeColors", () => {
  it("classifies dark and light colors by WCAG relative luminance", () => {
    expect(isLightColor("#ffffff")).toBe(true);
    expect(isLightColor("#fdf6e3")).toBe(true);
    expect(isLightColor("#f0f4f8")).toBe(true);
    expect(isLightColor("#111924")).toBe(false);
    expect(isLightColor("#1a1b26")).toBe(false);
    expect(isLightColor("#2e3440")).toBe(false);
  });

  it("keeps WCAG AA (>= 4.5:1) primary button contrast across all presets and edge custom accents", () => {
    for (const preset of THEME_PRESETS) {
      const button = computeAccessiblePrimaryButton(preset.accent, preset.mode);
      expect(
        contrastRatio(button.fill, button.foreground),
        `${preset.id} (${preset.mode})`
      ).toBeGreaterThanOrEqual(4.5);
    }

    const edgeAccents = [
      "#ffff00",
      "#00ff88",
      "#64a8ff",
      "#777777",
      "#2b7a78",
      "#5570aa",
      "#d946ef",
      "#111111",
      "#f5f5f5"
    ];
    for (const accent of edgeAccents) {
      for (const mode of ["dark", "light"] as const) {
        const button = computeAccessiblePrimaryButton(accent, mode);
        expect(
          contrastRatio(button.fill, button.foreground),
          `${accent} in ${mode}`
        ).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it("derives readable surface, border, and hover scales for both light and dark custom backgrounds", () => {
    const githubLight = deriveBackgroundVariables("#ffffff");
    expect(githubLight["--color-bg-surface"]).toBe("#ffffff");
    expect(githubLight["--color-border"]).not.toBe("#ffffff");
    expect(githubLight["--color-bg-hover"]).not.toBe("#ffffff");
    expect(githubLight["--color-interactive-mix"]).toBe("#0f1e30");
    expect(
      contrastRatio(
        githubLight["--color-bg-surface"],
        githubLight["--color-border"]
      )
    ).toBeGreaterThan(1.3);

    const solarizedLight = deriveBackgroundVariables("#fdf6e3");
    expect(solarizedLight["--color-interactive-mix"]).toBe("#2b2518");
    expect(solarizedLight["--color-code-bg"]).not.toBe("#fdf6e3");
    expect(
      contrastRatio(
        solarizedLight["--color-bg-surface"],
        solarizedLight["--color-border"]
      )
    ).toBeGreaterThan(1.3);

    const tokyoNight = deriveBackgroundVariables("#1a1b26");
    expect(tokyoNight["--color-bg-page"]).toBe("#1a1b26");
    expect(tokyoNight["--color-code-bg"]).not.toBe("#1a1b26");
    expect(tokyoNight["--color-interactive-mix"]).toBe("#ffffff");
    expect(
      contrastRatio(
        tokyoNight["--color-bg-surface"],
        tokyoNight["--color-border"]
      )
    ).toBeGreaterThan(1.4);
  });

  it("derives accent variables that bind primary button fill and foreground", () => {
    const lightSolarized = deriveAccentVariables("#268bd2", "light");
    expect(lightSolarized["--color-primary"]).toBe("#268bd2");
    expect(lightSolarized["--color-on-primary-fill"]).toBe("#ffffff");
    expect(
      contrastRatio(
        lightSolarized["--color-primary-fill"],
        lightSolarized["--color-on-primary-fill"]
      )
    ).toBeGreaterThanOrEqual(4.5);

    const darkTokyo = deriveAccentVariables("#7aa2f7", "dark");
    expect(darkTokyo["--color-primary"]).toBe("#7aa2f7");
    expect(darkTokyo["--color-on-primary-fill"]).toBe("#071411");
  });

  it("aligns data-theme with custom background polarity and cleanly removes inline overrides on reset", () => {
    const root = document.createElement("html");

    const effective = applyAppearanceTheme(root, {
      theme: "dark",
      uiColor: "#268bd2",
      backgroundColor: "#fdf6e3"
    });
    expect(effective).toBe("light");
    expect(root.dataset.theme).toBe("light");
    expect(root.style.getPropertyValue("--color-primary")).toBe("#268bd2");
    expect(root.style.getPropertyValue("--color-interactive-mix")).toBe(
      "#2b2518"
    );

    const resetTheme = applyAppearanceTheme(root, {
      theme: "dark",
      uiColor: null,
      backgroundColor: null
    });
    expect(resetTheme).toBe("dark");
    expect(root.dataset.theme).toBe("dark");
    for (const property of [
      ...ACCENT_CSS_PROPERTIES,
      ...BACKGROUND_CSS_PROPERTIES
    ]) {
      expect(root.style.getPropertyValue(property)).toBe("");
    }
  });

  it("matches default presets when custom colors are cleared and custom presets by exact color pair", () => {
    const defaultDark = THEME_PRESETS.find((preset) => preset.id === "default-dark")!;
    const defaultLight = THEME_PRESETS.find((preset) => preset.id === "default-light")!;
    const githubLight = THEME_PRESETS.find((preset) => preset.id === "github-light")!;

    expect(
      isThemePresetActive(defaultDark, {
        theme: "dark",
        uiColor: null,
        backgroundColor: null
      })
    ).toBe(true);
    expect(
      isThemePresetActive(defaultLight, {
        theme: "dark",
        uiColor: null,
        backgroundColor: null
      })
    ).toBe(false);
    expect(
      isThemePresetActive(defaultLight, {
        theme: "light",
        uiColor: null,
        backgroundColor: null
      })
    ).toBe(true);
    expect(
      isThemePresetActive(githubLight, {
        theme: "light",
        uiColor: "#0969DA",
        backgroundColor: "#FFFFFF"
      })
    ).toBe(true);
    expect(
      resolveEffectiveTheme({
        theme: "dark",
        backgroundColor: "#ffffff"
      })
    ).toBe("light");
  });
});

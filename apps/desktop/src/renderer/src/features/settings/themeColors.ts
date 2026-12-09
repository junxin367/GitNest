export type ThemeMode = "dark" | "light";

export interface AppearanceColorConfig {
  readonly theme: ThemeMode;
  readonly uiColor?: string | null | undefined;
  readonly backgroundColor?: string | null | undefined;
}

export interface ThemePreset {
  readonly id: string;
  readonly name: string;
  readonly mode: ThemeMode;
  readonly accent: string;
  readonly background: string;
  readonly text: string;
  readonly isDefault?: boolean;
}

export interface AccessibleButtonColors {
  readonly fill: string;
  readonly foreground: string;
}

export const DEFAULT_DARK_APPEARANCE = {
  accent: "#2ec4b6",
  background: "#111924"
} as const;

export const DEFAULT_LIGHT_APPEARANCE = {
  accent: "#06736a",
  background: "#f0f4f8"
} as const;

export const THEME_PRESETS: readonly ThemePreset[] = [
  {
    id: "default-dark",
    name: "默认深色",
    mode: "dark",
    accent: DEFAULT_DARK_APPEARANCE.accent,
    background: DEFAULT_DARK_APPEARANCE.background,
    text: "#e6edf6",
    isDefault: true
  },
  {
    id: "default-light",
    name: "默认浅色",
    mode: "light",
    accent: DEFAULT_LIGHT_APPEARANCE.accent,
    background: DEFAULT_LIGHT_APPEARANCE.background,
    text: "#17222e",
    isDefault: true
  },
  {
    id: "tokyo-night",
    name: "Tokyo Night",
    mode: "dark",
    accent: "#7aa2f7",
    background: "#1a1b26",
    text: "#c0caf5"
  },
  {
    id: "catppuccin",
    name: "Catppuccin",
    mode: "dark",
    accent: "#cba6f7",
    background: "#1e1e2e",
    text: "#cdd6f4"
  },
  {
    id: "nord",
    name: "Nord",
    mode: "dark",
    accent: "#88c0d0",
    background: "#2e3440",
    text: "#eceff4"
  },
  {
    id: "dracula",
    name: "Dracula",
    mode: "dark",
    accent: "#bd93f9",
    background: "#282a36",
    text: "#f8f8f2"
  },
  {
    id: "gruvbox",
    name: "Gruvbox",
    mode: "dark",
    accent: "#fabd2f",
    background: "#282828",
    text: "#ebdbb2"
  },
  {
    id: "solarized-light",
    name: "Solarized Light",
    mode: "light",
    accent: "#268bd2",
    background: "#fdf6e3",
    text: "#657b83"
  },
  {
    id: "monokai",
    name: "Monokai",
    mode: "dark",
    accent: "#a6e22e",
    background: "#272822",
    text: "#f8f8f2"
  },
  {
    id: "one-dark",
    name: "One Dark",
    mode: "dark",
    accent: "#61afef",
    background: "#282c34",
    text: "#abb2bf"
  },
  {
    id: "github-light",
    name: "GitHub Light",
    mode: "light",
    accent: "#0969da",
    background: "#ffffff",
    text: "#1f2328"
  },
  {
    id: "rose-pine",
    name: "Rosé Pine",
    mode: "dark",
    accent: "#c4a7e7",
    background: "#191724",
    text: "#e0def4"
  }
] as const;

export const ACCENT_CSS_PROPERTIES = [
  "--color-primary",
  "--color-primary-strong",
  "--color-primary-soft",
  "--color-primary-fill",
  "--color-on-primary-fill",
  "--color-on-primary",
  "--color-focus"
] as const;

export const BACKGROUND_CSS_PROPERTIES = [
  "--color-bg-page",
  "--color-bg-surface",
  "--color-bg-subtle",
  "--color-bg-muted",
  "--color-bg-hover",
  "--color-border",
  "--color-border-subtle",
  "--color-code-bg",
  "--titlebar",
  "--rail",
  "--sidebar",
  "--scrollbar",
  "--color-interactive-mix"
] as const;

export type AccentCssProperty = (typeof ACCENT_CSS_PROPERTIES)[number];
export type BackgroundCssProperty = (typeof BACKGROUND_CSS_PROPERTIES)[number];

const HEX_COLOR_PATTERN = /^#[0-9a-f]{6}$/i;
const DARK_ON_ACCENT = "#071411";
const LIGHT_ON_ACCENT = "#ffffff";
const LIGHT_LUMINANCE_THRESHOLD = 0.36;
const WARM_SHADE_INK = "#2b2518";
const COOL_SHADE_INK = "#0f1e30";

interface RgbColor {
  readonly r: number;
  readonly g: number;
  readonly b: number;
}

export function normalizeHexColor(
  value: string | null | undefined
): string | null {
  if (!value) {
    return null;
  }
  const trimmed = value.trim();
  return HEX_COLOR_PATTERN.test(trimmed) ? trimmed.toLowerCase() : null;
}

function parseHexColor(hex: string): RgbColor {
  const normalized = normalizeHexColor(hex);
  if (!normalized) {
    throw new Error(`Invalid hex color: ${hex}`);
  }
  return {
    r: Number.parseInt(normalized.slice(1, 3), 16),
    g: Number.parseInt(normalized.slice(3, 5), 16),
    b: Number.parseInt(normalized.slice(5, 7), 16)
  };
}

function formatHexChannel(value: number): string {
  return Math.max(0, Math.min(255, Math.round(value)))
    .toString(16)
    .padStart(2, "0");
}

function rgbToHex({ r, g, b }: RgbColor): string {
  return `#${formatHexChannel(r)}${formatHexChannel(g)}${formatHexChannel(b)}`;
}

export function mixHex(hexA: string, hexB: string, weightB: number): string {
  const a = parseHexColor(hexA);
  const b = parseHexColor(hexB);
  const t = Math.max(0, Math.min(1, weightB));
  return rgbToHex({
    r: a.r + (b.r - a.r) * t,
    g: a.g + (b.g - a.g) * t,
    b: a.b + (b.b - a.b) * t
  });
}

export function rgbaHex(hex: string, alpha: number): string {
  const { r, g, b } = parseHexColor(hex);
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

function linearizeChannel(channel: number): number {
  const normalized = channel / 255;
  return normalized <= 0.03928
    ? normalized / 12.92
    : Math.pow((normalized + 0.055) / 1.055, 2.4);
}

export function relativeLuminance(hex: string): number {
  const { r, g, b } = parseHexColor(hex);
  return (
    0.2126 * linearizeChannel(r) +
    0.7152 * linearizeChannel(g) +
    0.0722 * linearizeChannel(b)
  );
}

export function contrastRatio(hexA: string, hexB: string): number {
  const l1 = relativeLuminance(hexA);
  const l2 = relativeLuminance(hexB);
  const lighter = Math.max(l1, l2);
  const darker = Math.min(l1, l2);
  return (lighter + 0.05) / (darker + 0.05);
}

export function isLightColor(hex: string): boolean {
  return relativeLuminance(hex) > LIGHT_LUMINANCE_THRESHOLD;
}

export function resolveEffectiveTheme(
  appearance: AppearanceColorConfig
): ThemeMode {
  const background = normalizeHexColor(appearance.backgroundColor);
  if (background) {
    return isLightColor(background) ? "light" : "dark";
  }
  return appearance.theme;
}

export function computeAccessiblePrimaryButton(
  accentHex: string,
  mode: ThemeMode
): AccessibleButtonColors {
  const normalized = normalizeHexColor(accentHex);
  if (!normalized) {
    return mode === "light"
      ? { fill: DEFAULT_LIGHT_APPEARANCE.accent, foreground: LIGHT_ON_ACCENT }
      : { fill: DEFAULT_DARK_APPEARANCE.accent, foreground: DARK_ON_ACCENT };
  }

  const whiteRatio = contrastRatio(normalized, LIGHT_ON_ACCENT);
  const darkRatio = contrastRatio(normalized, DARK_ON_ACCENT);

  if (mode === "light") {
    let fill = normalized;
    for (let step = 0.08; contrastRatio(fill, LIGHT_ON_ACCENT) < 4.6 && step <= 0.86; step += 0.06) {
      fill = mixHex(normalized, "#000000", step);
    }
    return { fill, foreground: LIGHT_ON_ACCENT };
  }

  if (darkRatio >= 6.0) {
    return { fill: normalized, foreground: DARK_ON_ACCENT };
  }
  if (whiteRatio >= 4.6) {
    return { fill: normalized, foreground: LIGHT_ON_ACCENT };
  }

  if (darkRatio >= whiteRatio) {
    let fill = mixHex(normalized, "#ffffff", 0.14);
    for (let step = 0.2; contrastRatio(fill, DARK_ON_ACCENT) < 4.6 && step <= 0.86; step += 0.06) {
      fill = mixHex(normalized, "#ffffff", step);
    }
    return { fill, foreground: DARK_ON_ACCENT };
  }

  let fill = mixHex(normalized, "#000000", 0.18);
  for (let step = 0.24; contrastRatio(fill, LIGHT_ON_ACCENT) < 4.6 && step <= 0.86; step += 0.06) {
    fill = mixHex(normalized, "#000000", step);
  }
  return { fill, foreground: LIGHT_ON_ACCENT };
}

export function deriveAccentVariables(
  uiColor: string,
  mode: ThemeMode
): Record<AccentCssProperty, string> {
  const normalized = normalizeHexColor(uiColor);
  if (!normalized) {
    throw new Error(`Invalid accent color: ${uiColor}`);
  }
  const button = computeAccessiblePrimaryButton(normalized, mode);
  return {
    "--color-primary": normalized,
    "--color-primary-strong": mixHex(
      normalized,
      "#000000",
      mode === "light" ? 0.16 : 0.14
    ),
    "--color-primary-soft": rgbaHex(normalized, mode === "light" ? 0.11 : 0.15),
    "--color-primary-fill": button.fill,
    "--color-on-primary-fill": button.foreground,
    "--color-on-primary": button.foreground,
    "--color-focus":
      mode === "light"
        ? mixHex(normalized, "#000000", 0.08)
        : mixHex(normalized, "#ffffff", 0.24)
  };
}

export function deriveBackgroundVariables(
  backgroundColor: string
): Record<BackgroundCssProperty, string> {
  const normalized = normalizeHexColor(backgroundColor);
  if (!normalized) {
    throw new Error(`Invalid background color: ${backgroundColor}`);
  }

  if (isLightColor(normalized)) {
    const rgb = parseHexColor(normalized);
    const shadeInk = rgb.r - rgb.b > 12 ? WARM_SHADE_INK : COOL_SHADE_INK;
    return {
      "--color-bg-page": mixHex(normalized, shadeInk, 0.03),
      "--color-bg-surface": mixHex(normalized, "#ffffff", 0.65),
      "--color-bg-subtle": mixHex(normalized, shadeInk, 0.035),
      "--color-bg-muted": mixHex(normalized, shadeInk, 0.07),
      "--color-bg-hover": mixHex(normalized, shadeInk, 0.095),
      "--color-border": mixHex(normalized, shadeInk, 0.19),
      "--color-border-subtle": mixHex(normalized, shadeInk, 0.1),
      "--color-code-bg": mixHex(normalized, "#ffffff", 0.45),
      "--titlebar": mixHex(normalized, shadeInk, 0.07),
      "--rail": mixHex(normalized, shadeInk, 0.05),
      "--sidebar": mixHex(normalized, shadeInk, 0.025),
      "--scrollbar": mixHex(normalized, shadeInk, 0.24),
      "--color-interactive-mix": shadeInk
    };
  }

  return {
    "--color-bg-page": normalized,
    "--color-bg-surface": mixHex(normalized, "#ffffff", 0.045),
    "--color-bg-subtle": mixHex(normalized, "#ffffff", 0.085),
    "--color-bg-muted": mixHex(normalized, "#ffffff", 0.13),
    "--color-bg-hover": mixHex(normalized, "#ffffff", 0.17),
    "--color-border": mixHex(normalized, "#ffffff", 0.21),
    "--color-border-subtle": mixHex(normalized, "#ffffff", 0.1),
    "--color-code-bg": mixHex(normalized, "#000000", 0.14),
    "--titlebar": mixHex(normalized, "#000000", 0.22),
    "--rail": mixHex(normalized, "#000000", 0.15),
    "--sidebar": mixHex(normalized, "#000000", 0.07),
    "--scrollbar": mixHex(normalized, "#ffffff", 0.24),
    "--color-interactive-mix": "#ffffff"
  };
}

export function isThemePresetActive(
  preset: ThemePreset,
  appearance: AppearanceColorConfig
): boolean {
  const uiColor = normalizeHexColor(appearance.uiColor);
  const backgroundColor = normalizeHexColor(appearance.backgroundColor);

  if (preset.isDefault) {
    if (!uiColor && !backgroundColor) {
      return appearance.theme === preset.mode;
    }
    return (
      uiColor === preset.accent && backgroundColor === preset.background
    );
  }

  return uiColor === preset.accent && backgroundColor === preset.background;
}

export function applyAppearanceTheme(
  root: HTMLElement,
  appearance: AppearanceColorConfig
): ThemeMode {
  const effectiveTheme = resolveEffectiveTheme(appearance);
  root.dataset.theme = effectiveTheme;

  const uiColor = normalizeHexColor(appearance.uiColor);
  if (!uiColor) {
    for (const property of ACCENT_CSS_PROPERTIES) {
      root.style.removeProperty(property);
    }
  } else {
    const accentVariables = deriveAccentVariables(uiColor, effectiveTheme);
    for (const property of ACCENT_CSS_PROPERTIES) {
      root.style.setProperty(property, accentVariables[property]);
    }
  }

  const backgroundColor = normalizeHexColor(appearance.backgroundColor);
  if (!backgroundColor) {
    for (const property of BACKGROUND_CSS_PROPERTIES) {
      root.style.removeProperty(property);
    }
  } else {
    const backgroundVariables = deriveBackgroundVariables(backgroundColor);
    for (const property of BACKGROUND_CSS_PROPERTIES) {
      root.style.setProperty(property, backgroundVariables[property]);
    }
  }

  return effectiveTheme;
}

export type ColorMode = 'dark' | 'light' | 'system'
export type ThemeId = 'neutral' | 'amber' | 'cobalt' | 'emerald' | 'violet' | 'crimson' | 'oled'
export type RadiusPreset = 'sharp' | 'compact' | 'standard' | 'rounded'

export interface ThemePreset {
  id: ThemeId
  name: string
  description: string
  /** Representative hex swatches for the UI picker (surface, card, primary) */
  swatches: {
    dark: [string, string, string]
    light: [string, string, string]
  }
}

export interface RadiusOption {
  id: RadiusPreset
  label: string
  value: string
  pxLabel: string
}

export const THEME_PRESETS: ThemePreset[] = [
  {
    id: 'neutral',
    name: 'Neutral',
    description: 'Clean monochrome zinc surfaces with crisp high-contrast accents.',
    swatches: {
      dark: ['#111113', '#1c1c20', '#fafafa'],
      light: ['#ffffff', '#f4f4f5', '#18181b'],
    },
  },
  {
    id: 'amber',
    name: 'Cinema Amber',
    description: 'Warm theater gold accents inspired by classic marquee signage.',
    swatches: {
      dark: ['#121110', '#1e1b18', '#f59e0b'],
      light: ['#fffdf9', '#f7f3eb', '#d97706'],
    },
  },
  {
    id: 'cobalt',
    name: 'Cobalt',
    description: 'Cool slate surfaces paired with a vibrant sapphire blue accent.',
    swatches: {
      dark: ['#0f131a', '#171e29', '#3b82f6'],
      light: ['#f8fafc', '#f1f5f9', '#2563eb'],
    },
  },
  {
    id: 'emerald',
    name: 'Emerald',
    description: 'Deep charcoal neutrals with crisp emerald green highlights.',
    swatches: {
      dark: ['#0f1412', '#17201c', '#10b981'],
      light: ['#f8fcfa', '#eff7f3', '#059669'],
    },
  },
  {
    id: 'violet',
    name: 'Violet',
    description: 'Subtle indigo-tinted surfaces with an electric violet accent.',
    swatches: {
      dark: ['#12101a', '#1b1826', '#8b5cf6'],
      light: ['#faf9ff', '#f3f1fb', '#7c3aed'],
    },
  },
  {
    id: 'crimson',
    name: 'Crimson',
    description: 'Bold cinema red accents on neutral dark and light surfaces.',
    swatches: {
      dark: ['#141011', '#1f181a', '#ef4444'],
      light: ['#fffafa', '#f9f1f1', '#dc2626'],
    },
  },
  {
    id: 'oled',
    name: 'Midnight OLED',
    description: 'True pitch-black dark background with crisp sky-blue accents.',
    swatches: {
      dark: ['#000000', '#0c0d10', '#38bdf8'],
      light: ['#f8fafc', '#eef2f6', '#0284c7'],
    },
  },
]

export const RADIUS_OPTIONS: RadiusOption[] = [
  { id: 'sharp', label: 'Sharp', value: '0.125rem', pxLabel: '2px' },
  { id: 'compact', label: 'Compact', value: '0.25rem', pxLabel: '4px' },
  { id: 'standard', label: 'Standard', value: '0.375rem', pxLabel: '6px' },
  { id: 'rounded', label: 'Rounded', value: '0.5rem', pxLabel: '8px' },
]

export function getRadiusValue(preset: RadiusPreset): string {
  return RADIUS_OPTIONS.find((r) => r.id === preset)?.value ?? '0.25rem'
}

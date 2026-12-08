import type en from './locales/en.json'

export type MessageSchema = typeof en

export type TextDirection = 'ltr' | 'rtl'

export interface LocaleDefinition {
  /** BCP-47 language tag (e.g. 'en', 'es', 'pt-BR'). */
  code: string
  /** English display name (e.g. 'Spanish'). */
  name: string
  /** Endonym displayed in the language switcher (e.g. 'Español'). */
  nativeName: string
  /** Text direction applied to <html dir="..."> when active. */
  dir: TextDirection
  /**
   * Lazy loader for non-default locale bundles so additional languages
   * are code-split out of the initial bundle. Omit for the default bundled locale.
   */
  loader?: () => Promise<{ default: Partial<MessageSchema> }>
}

export const DEFAULT_LOCALE = 'en' as const

/**
 * Registry of installed UI locales.
 *
 * Adding a new language only requires:
 * 1. Dropping `ui/src/i18n/locales/<code>.json`
 * 2. Adding an entry here with `loader: () => import('./locales/<code>.json')`
 */
export const SUPPORTED_LOCALES = [
  {
    code: 'en',
    name: 'English',
    nativeName: 'English',
    dir: 'ltr',
  },
] as const satisfies readonly LocaleDefinition[]

export type SupportedLocale = (typeof SUPPORTED_LOCALES)[number]['code']
export type LocalePreference = 'auto' | SupportedLocale

export function isSupportedLocale(code: string | null | undefined): code is SupportedLocale {
  if (!code) return false
  return SUPPORTED_LOCALES.some((entry) => entry.code === code)
}

export function getLocaleDefinition(code: string): LocaleDefinition {
  return SUPPORTED_LOCALES.find((entry) => entry.code === code) ?? SUPPORTED_LOCALES[0]
}

/**
 * Resolve the best supported locale from a browser language list (e.g. `navigator.languages`).
 * Checks exact case-insensitive matches first (e.g. `pt-BR`), then base-language matches (`es-MX` -> `es`).
 */
export function resolveBrowserLocale(
  languages?: readonly string[],
  available: readonly LocaleDefinition[] = SUPPORTED_LOCALES,
): string {
  const candidates =
    languages ??
    (typeof navigator !== 'undefined'
      ? navigator.languages && navigator.languages.length > 0
        ? navigator.languages
        : navigator.language
          ? [navigator.language]
          : []
      : [])

  for (const raw of candidates) {
    const normalized = raw.trim().toLowerCase()
    if (!normalized) continue

    const exact = available.find((entry) => entry.code.toLowerCase() === normalized)
    if (exact) return exact.code

    const base = normalized.split('-')[0]
    if (base) {
      const baseMatch = available.find((entry) => entry.code.toLowerCase() === base)
      if (baseMatch) return baseMatch.code
    }
  }

  return DEFAULT_LOCALE
}

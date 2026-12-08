import { createI18n } from 'vue-i18n'
import en from './locales/en.json'
import {
  DEFAULT_LOCALE,
  getLocaleDefinition,
  type MessageSchema,
  type SupportedLocale,
} from './locales'

export type { LocaleDefinition, LocalePreference, MessageSchema, SupportedLocale, TextDirection } from './locales'
export { DEFAULT_LOCALE, getLocaleDefinition, isSupportedLocale, resolveBrowserLocale, SUPPORTED_LOCALES } from './locales'

export const i18n = createI18n<[MessageSchema], string, false>({
  legacy: false,
  locale: DEFAULT_LOCALE,
  fallbackLocale: DEFAULT_LOCALE,
  messages: {
    en,
  },
})

const loadedLocales = new Set<string>([DEFAULT_LOCALE])
const inflightLoads = new Map<string, Promise<void>>()

export function applyDocumentLocale(locale: string): void {
  if (typeof document === 'undefined') return
  const def = getLocaleDefinition(locale)
  document.documentElement.setAttribute('lang', def.code)
  document.documentElement.setAttribute('dir', def.dir)
}

/**
 * Lazy-load a locale's message bundle (if not already loaded), activate it on the
 * global vue-i18n instance, and update `<html lang>` and `<html dir>`.
 */
export async function loadAndApplyLocale(locale: SupportedLocale): Promise<SupportedLocale> {
  const def = getLocaleDefinition(locale)

  if (!loadedLocales.has(def.code) && def.loader) {
    let pending = inflightLoads.get(def.code)
    if (!pending) {
      pending = def
        .loader()
        .then((mod) => {
          i18n.global.setLocaleMessage(def.code, mod.default as MessageSchema)
          loadedLocales.add(def.code)
        })
        .finally(() => {
          inflightLoads.delete(def.code)
        })
      inflightLoads.set(def.code, pending)
    }
    await pending
  }

  i18n.global.locale.value = def.code
  applyDocumentLocale(def.code)
  return def.code as SupportedLocale
}

/**
 * Helper for Vitest component tests that mount components using `useI18n()` or `$t()`.
 */
export function createTestI18n(locale: string = DEFAULT_LOCALE) {
  return createI18n<[MessageSchema], string, false>({
    legacy: false,
    locale,
    fallbackLocale: DEFAULT_LOCALE,
    messages: {
      en,
    },
  })
}

import { describe, expect, it } from 'vitest'
import {
  DEFAULT_LOCALE,
  isSupportedLocale,
  resolveBrowserLocale,
  type LocaleDefinition,
} from './locales'

const SAMPLE_LOCALES: readonly LocaleDefinition[] = [
  { code: 'en', name: 'English', nativeName: 'English', dir: 'ltr' },
  { code: 'es', name: 'Spanish', nativeName: 'Español', dir: 'ltr' },
  { code: 'pt-BR', name: 'Portuguese (Brazil)', nativeName: 'Português (Brasil)', dir: 'ltr' },
  { code: 'ar', name: 'Arabic', nativeName: 'العربية', dir: 'rtl' },
]

describe('i18n locale resolution', () => {
  it('validates supported locale codes', () => {
    expect(isSupportedLocale('en')).toBe(true)
    expect(isSupportedLocale('auto')).toBe(false)
    expect(isSupportedLocale('')).toBe(false)
    expect(isSupportedLocale(null)).toBe(false)
    expect(isSupportedLocale(undefined)).toBe(false)
  })

  it('matches exact regional locales case-insensitively', () => {
    expect(resolveBrowserLocale(['pt-br', 'en-US'], SAMPLE_LOCALES)).toBe('pt-BR')
  })

  it('falls back from regional tag to base language', () => {
    expect(resolveBrowserLocale(['es-MX', 'en-US'], SAMPLE_LOCALES)).toBe('es')
  })

  it('respects priority order in browser language preferences', () => {
    expect(resolveBrowserLocale(['ja-JP', 'ar-EG', 'es-ES'], SAMPLE_LOCALES)).toBe('ar')
  })

  it('falls back to default locale when nothing matches', () => {
    expect(resolveBrowserLocale(['ja-JP', 'ko-KR'], SAMPLE_LOCALES)).toBe(DEFAULT_LOCALE)
    expect(resolveBrowserLocale([], SAMPLE_LOCALES)).toBe(DEFAULT_LOCALE)
  })
})

import { createPinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { APPEARANCE_STORAGE_KEY, useAppearanceStore } from './appearance'

function createMemoryStorage() {
  const map = new Map<string, string>()
  return {
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => {
      map.set(k, v)
    },
    removeItem: (k: string) => {
      map.delete(k)
    },
    clear: () => {
      map.clear()
    },
  }
}

describe('appearance store', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.stubGlobal('localStorage', createMemoryStorage())
    document.documentElement.className = ''
    document.documentElement.removeAttribute('data-theme')
    document.documentElement.style.removeProperty('--radius')
  })

  it('defaults to dark neutral compact and applies to documentElement', () => {
    const store = useAppearanceStore()
    store.init()

    expect(store.colorMode).toBe('dark')
    expect(store.resolvedDark).toBe(true)
    expect(store.theme).toBe('neutral')
    expect(store.radius).toBe('compact')
    expect(document.documentElement.classList.contains('dark')).toBe(true)
    expect(document.documentElement.getAttribute('data-theme')).toBeNull()
    expect(document.documentElement.style.getPropertyValue('--radius')).toBe('0.25rem')
  })

  it('toggles between dark and light mode and persists theme + radius', () => {
    const store = useAppearanceStore()
    store.init()

    store.toggleColorMode()
    expect(store.colorMode).toBe('light')
    expect(store.resolvedDark).toBe(false)
    expect(document.documentElement.classList.contains('dark')).toBe(false)

    store.setTheme('amber')
    expect(document.documentElement.getAttribute('data-theme')).toBe('amber')

    store.setRadius('sharp')
    expect(document.documentElement.style.getPropertyValue('--radius')).toBe('0.125rem')

    const saved = JSON.parse(localStorage.getItem(APPEARANCE_STORAGE_KEY) || '{}')
    expect(saved).toEqual({ colorMode: 'light', theme: 'amber', radius: 'sharp' })
  })

  it('resets back to defaults cleanly', () => {
    const store = useAppearanceStore()
    store.init()
    store.setColorMode('light')
    store.setTheme('oled')
    store.setRadius('rounded')

    store.resetDefaults()
    expect(store.colorMode).toBe('dark')
    expect(store.theme).toBe('neutral')
    expect(store.radius).toBe('compact')
    expect(document.documentElement.classList.contains('dark')).toBe(true)
    expect(document.documentElement.getAttribute('data-theme')).toBeNull()
  })
})

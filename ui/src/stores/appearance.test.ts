import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { APPEARANCE_STORAGE_KEY, useAppearanceStore } from './appearance'
import { useAuthStore } from './auth'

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

  afterEach(() => {
    vi.unstubAllGlobals()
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

  it('syncs preferences from server and persists updates when signed in', async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      new Response(
        JSON.stringify({
          appearance: { color_mode: 'light', theme: 'cobalt', radius: 'standard' },
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      ),
    )
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''

    const auth = useAuthStore()
    auth.user = {
      id: 'u1',
      username: 'alice',
      email: 'alice@example.com',
      roles: ['User'],
      permissions: ['library.view'],
      auth_method: 'session',
      preferences: {
        appearance: { color_mode: 'dark', theme: 'violet', radius: 'rounded' },
      },
    }

    const store = useAppearanceStore()
    store.init()
    store.syncFromServer(auth.user.preferences?.appearance)

    expect(store.theme).toBe('violet')
    expect(store.radius).toBe('rounded')
    expect(document.documentElement.getAttribute('data-theme')).toBe('violet')

    store.setTheme('cobalt')
    await Promise.resolve()

    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/auth/me/preferences',
      expect.objectContaining({
        method: 'PATCH',
      }),
    )
    const body = JSON.parse(fetchMock.mock.calls[0][1].body as string)
    expect(body).toEqual({
      appearance: { color_mode: 'dark', theme: 'cobalt', radius: 'rounded' },
    })
  })

  it('preserves pre-login localStorage preferences when server preferences are unset', () => {
    localStorage.setItem(
      APPEARANCE_STORAGE_KEY,
      JSON.stringify({ colorMode: 'light', theme: 'amber', radius: 'sharp' }),
    )
    const store = useAppearanceStore()
    store.init()
    store.syncFromServer(null)

    expect(store.colorMode).toBe('light')
    expect(store.theme).toBe('amber')
    expect(store.radius).toBe('sharp')
    expect(document.documentElement.getAttribute('data-theme')).toBe('amber')
  })
})

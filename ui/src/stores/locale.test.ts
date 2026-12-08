import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useAuthStore } from './auth'
import { LOCALE_STORAGE_KEY, useLocaleStore } from './locale'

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

describe('locale store', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.stubGlobal('localStorage', createMemoryStorage())
    document.documentElement.removeAttribute('lang')
    document.documentElement.removeAttribute('dir')
  })

  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('defaults to auto resolving to en and sets html lang and dir', async () => {
    const store = useLocaleStore()
    store.init()
    await Promise.resolve()

    expect(store.preference).toBe('auto')
    expect(store.activeLocale).toBe('en')
    expect(store.direction).toBe('ltr')
    expect(document.documentElement.getAttribute('lang')).toBe('en')
    expect(document.documentElement.getAttribute('dir')).toBe('ltr')
  })

  it('persists explicit locale selection to localStorage and syncs when signed in', async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      new Response(JSON.stringify({ locale: 'en' }), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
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
      preferences: {},
    }

    const store = useLocaleStore()
    store.init()
    await store.setLocale('en')
    await Promise.resolve()

    expect(store.preference).toBe('en')
    expect(JSON.parse(localStorage.getItem(LOCALE_STORAGE_KEY) || '{}')).toEqual({ locale: 'en' })
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/auth/me/preferences',
      expect.objectContaining({ method: 'PATCH' }),
    )
    const body = JSON.parse(fetchMock.mock.calls[0][1].body as string)
    expect(body).toEqual({ locale: 'en' })
  })

  it('syncs server locale preference and ignores unsupported values gracefully', async () => {
    localStorage.setItem(LOCALE_STORAGE_KEY, JSON.stringify({ locale: 'en' }))
    const store = useLocaleStore()
    store.init()
    await Promise.resolve()

    expect(store.preference).toBe('en')

    store.syncFromServer('zz-INVALID')
    await Promise.resolve()
    expect(store.preference).toBe('en')

    store.syncFromServer('auto')
    await Promise.resolve()
    expect(store.preference).toBe('auto')
    expect(JSON.parse(localStorage.getItem(LOCALE_STORAGE_KEY) || '{}')).toEqual({ locale: 'auto' })
  })
})

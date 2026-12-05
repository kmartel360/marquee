import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useAuthStore } from './auth'

describe('useAuthStore', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    setActivePinia(createPinia())
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('detects setupRequired=true on fresh instance without calling /me', async () => {
    fetchMock.mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          setup_required: true,
          local_login_enabled: true,
          base_path: '',
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      ),
    )

    const store = useAuthStore()
    await store.bootstrap()

    expect(store.initialized).toBe(true)
    expect(store.setupRequired).toBe(true)
    expect(store.user).toBeNull()
    expect(fetchMock).toHaveBeenCalledTimes(1)
  })

  it('loads authenticated user when session cookie is valid', async () => {
    fetchMock
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            setup_required: false,
            local_login_enabled: true,
            base_path: '',
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        ),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            id: 'u-1',
            username: 'admin',
            email: null,
            roles: ['Admin'],
            permissions: ['system.settings'],
            auth_method: 'session',
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        ),
      )

    const store = useAuthStore()
    await store.bootstrap()

    expect(store.setupRequired).toBe(false)
    expect(store.user?.username).toBe('admin')
    expect(store.user?.roles).toEqual(['Admin'])
  })
})

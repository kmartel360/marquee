import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import SetupView from './SetupView.vue'

describe('SetupView', () => {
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

  it('saves Prowlarr config via PUT /api/v1/indexers/prowlarr and triggers sync on the Indexers step', async () => {
    const auth = useAuthStore()
    auth.initialized = true
    auth.setupRequired = false
    auth.onboardingCompleted = false
    auth.user = {
      id: 'u-1',
      username: 'admin',
      email: null,
      roles: ['Admin'],
      permissions: ['system.settings', 'library.view', 'library.manage'],
      auth_method: 'session',
      preferences: {},
    }

    fetchMock.mockImplementation((url: string, init?: RequestInit) => {
      if (url === '/api/v1/auth/onboarding') {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              state: {
                completed: false,
                mode: 'full',
                current_step: 'indexers',
                checklist_dismissed: false,
              },
              checklist: {
                has_tmdb: true,
                libraries_count: 1,
                download_clients_count: 1,
                indexers_count: 0,
                media_servers_count: 0,
                notifications_count: 0,
              },
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      if (url === '/api/v1/indexers/prowlarr' && init?.method === 'PUT') {
        return Promise.resolve(new Response(JSON.stringify({ ok: true }), { status: 200 }))
      }
      if (url === '/api/v1/indexers/prowlarr/sync' && init?.method === 'POST') {
        return Promise.resolve(
          new Response(
            JSON.stringify({ indexers_created: 2, indexers_updated: 0, clients_created: 0 }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      if (url === '/api/v1/settings/metadata/tmdb') {
        return Promise.resolve(
          new Response(JSON.stringify({ configured: true }), {
            status: 200,
            headers: { 'Content-Type': 'application/json' },
          }),
        )
      }
      if (url === '/api/v1/indexers/prowlarr') {
        return Promise.resolve(
          new Response(JSON.stringify({ configured: false }), {
            status: 200,
            headers: { 'Content-Type': 'application/json' },
          }),
        )
      }
      return Promise.resolve(
        new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } }),
      )
    })

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/setup', name: 'setup', component: SetupView },
        { path: '/', name: 'home', component: { template: '<div />' } },
        { path: '/login', name: 'login', component: { template: '<div />' } },
      ],
    })
    await router.push('/setup')
    await router.isReady()

    const wrapper = mount(SetupView, {
      global: { plugins: [router] },
    })
    await flushPromises()

    // Find Prowlarr URL & API key inputs on the indexers step
    const urlInput = wrapper.find('input[placeholder*="9696"], input[type="url"]')
    const keyInput = wrapper.find('input[type="password"]')
    expect(urlInput.exists()).toBe(true)
    expect(keyInput.exists()).toBe(true)

    await urlInput.setValue('http://prowlarr:9696')
    await keyInput.setValue('test-prowlarr-key')

    const syncBtn = wrapper
      .findAll('button')
      .find((b) => b.text().toLowerCase().includes('save') && b.text().toLowerCase().includes('sync'))
    expect(syncBtn).toBeTruthy()
    await syncBtn!.trigger('click')
    await flushPromises()

    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/indexers/prowlarr',
      expect.objectContaining({ method: 'PUT' }),
    )
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/indexers/prowlarr/sync',
      expect.objectContaining({ method: 'POST' }),
    )
  })
})

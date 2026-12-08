import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import DashboardView from './DashboardView.vue'

class MockEventSource {
  addEventListener = vi.fn()
  close = vi.fn()
}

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

function makeMovieItem(id: string, title: string, missing: boolean) {
  return {
    id,
    media_type: 'movies',
    title,
    year: 2024,
    status: 'released',
    poster_url: null,
    created_at: '2026-12-01T12:00:00Z',
    monitored: true,
    versions: [
      {
        id: `v-${id}`,
        library_id: 'lib-movies',
        label: '1080p',
        edition: null,
        monitored: true,
        cutoff_unmet: false,
        total_size_bytes: missing ? 0 : 4_000_000_000,
        files: missing
          ? []
          : [
              {
                id: `f-${id}`,
                path: `/movies/${title}.mkv`,
                size_bytes: 4_000_000_000,
                resolution: '1080p',
                hdr: null,
                episode_id: null,
              },
            ],
      },
    ],
  }
}

describe('DashboardView', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    setActivePinia(createPinia())
    vi.stubGlobal('fetch', fetchMock)
    vi.stubGlobal('EventSource', MockEventSource)
    vi.stubGlobal('localStorage', createMemoryStorage())
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  async function mountDashboard(permissions: string[]) {
    const pinia = createPinia()
    setActivePinia(pinia)
    const auth = useAuthStore()
    auth.user = {
      id: 'user-1',
      username: 'admin',
      email: 'admin@example.com',
      roles: ['Admin'],
      permissions,
      auth_method: 'session',
    }

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/', component: DashboardView },
        { path: '/queue', component: { template: '<div />' } },
        { path: '/calendar', component: { template: '<div />' } },
        { path: '/setup', component: { template: '<div />' } },
        { path: '/library/:id', component: { template: '<div />' } },
        { path: '/media/:id', component: { template: '<div />' } },
        { path: '/settings/:section', component: { template: '<div />' } },
      ],
    })
    await router.push('/')
    await router.isReady()

    const wrapper = mount(DashboardView, {
      global: { plugins: [pinia, router] },
    })
    await flushPromises()
    return wrapper
  }

  it('renders KPI metrics, real total triage counts, and accessible segmented tabs', async () => {
    const items = [
      makeMovieItem('m-ok', 'Available Movie', false),
      ...Array.from({ length: 10 }, (_, idx) => makeMovieItem(`m-miss-${idx}`, `Missing Movie ${idx + 1}`, true)),
    ]

    fetchMock.mockImplementation((url: string) => {
      if (url === '/api/v1/library/items') {
        return Promise.resolve(new Response(JSON.stringify(items), { status: 200, headers: { 'Content-Type': 'application/json' } }))
      }
      if (url === '/api/v1/libraries') {
        return Promise.resolve(
          new Response(JSON.stringify([{ id: 'lib-movies', name: 'Movies', media_type: 'movies', root_folders: [] }]), {
            status: 200,
            headers: { 'Content-Type': 'application/json' },
          }),
        )
      }
      if (url === '/api/v1/downloads/queue') {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              clients: [{ client_id: 'c1', client_name: 'qBittorrent', ok: false, items_count: 0, error: 'Connection refused on port 8080' }],
              items: [],
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      if (url === '/api/v1/indexers') {
        return Promise.resolve(new Response(JSON.stringify([]), { status: 200, headers: { 'Content-Type': 'application/json' } }))
      }
      if (url === '/api/v1/system/tasks') {
        return Promise.resolve(new Response(JSON.stringify([]), { status: 200, headers: { 'Content-Type': 'application/json' } }))
      }
      if (url === '/api/v1/auth/onboarding') {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              state: { completed: true, mode: 'standard', current_step: 'done', checklist_dismissed: true },
              checklist: { has_tmdb: true, libraries_count: 1, download_clients_count: 1, indexers_count: 1, media_servers_count: 0, notifications_count: 0 },
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      return Promise.resolve(new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } }))
    })

    const wrapper = await mountDashboard(['library.manage', 'queue.view', 'system.settings', 'calendar.view'])

    expect(wrapper.text()).toContain('Overview across 1 library · 11 indexed titles')
    expect(wrapper.text()).toContain('Missing (10)')
    expect(wrapper.text()).toContain('Showing 8 of 10')
    expect(wrapper.text()).toContain('Connection refused on port 8080')

    // Filter Recently Added to TV (empty) and verify actionable filter reset instead of "No media indexed yet"
    const tvTab = wrapper.findAll('[role="tab"]').find((el) => el.text().trim() === 'TV')
    expect(tvTab).toBeDefined()
    await tvTab!.trigger('click')
    expect(tvTab!.attributes('aria-selected')).toBe('true')
    expect(wrapper.text()).toContain('No TV shows indexed yet.')
    expect(wrapper.text()).toContain('Show All Media')
  })

  it('disables boundary move buttons in customize mode and hides restricted controls', async () => {
    fetchMock.mockImplementation(() =>
      Promise.resolve(new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } })),
    )

    const wrapper = await mountDashboard([])

    // Restricted user should not see Add Title, Scan All, or Queue link button
    expect(wrapper.text()).not.toContain('Add Title')
    expect(wrapper.text()).not.toContain('Scan All')
    expect(wrapper.text()).toContain('Queue access restricted')

    // Enter customize mode
    const customizeBtn = wrapper.findAll('button').find((b) => b.text().includes('Customize'))
    expect(customizeBtn).toBeDefined()
    await customizeBtn!.trigger('click')

    // First widget's Move Earlier button is disabled
    const firstMoveUp = wrapper.find('button[aria-label="Move Library Summary earlier"]')
    expect(firstMoveUp.exists()).toBe(true)
    expect(firstMoveUp.attributes('disabled')).toBeDefined()

    // Last enabled widget's Move Later button is disabled
    const lastMoveDown = wrapper.find('button[aria-label="Move Services & Integrations later"]')
    expect(lastMoveDown.exists()).toBe(true)
    expect(lastMoveDown.attributes('disabled')).toBeDefined()
  })

  it('shows Add Title button for library managers and opens the AddMediaModal', async () => {
    fetchMock.mockImplementation((url: string) => {
      if (url.endsWith('/api/v1/libraries')) {
        return Promise.resolve(
          new Response(
            JSON.stringify([{ id: 'lib-movies', name: 'Movies', media_type: 'movies', default_tier: '4k', root_folders: [] }]),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      return Promise.resolve(new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } }))
    })

    const wrapper = await mountDashboard(['library.view', 'library.manage'])

    const addBtn = wrapper.findAll('button').find((b) => b.text().includes('Add Title'))
    expect(addBtn).toBeDefined()
    await addBtn!.trigger('click')
    await flushPromises()

    expect(wrapper.find('[role="dialog"]').exists()).toBe(true)
    wrapper.unmount()
  })
})

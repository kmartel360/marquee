import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import DiscoverView from './DiscoverView.vue'

describe('DiscoverView', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    const auth = useAuthStore()
    auth.user = {
      id: 'u1',
      username: 'admin',
      email: 'admin@example.com',
      roles: ['Admin'],
      permissions: ['library.view', 'library.manage'],
      auth_method: 'session',
    }
  })

  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('renders personalized Plex shelves, filters owned titles, and opens AddMediaModal', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = typeof input === 'string' ? input : input.toString()
      if (url.includes('/api/v1/discover/shelves')) {
        return new Response(
          JSON.stringify({
            tmdb_configured: true,
            plex_synced: true,
            shelves: [
              {
                key: 'foryou',
                items: [
                  {
                    tmdb_id: 999001,
                    media_type: 'movies',
                    title: 'Project Hail Mary',
                    year: 2026,
                    release_date: '2026-03-20',
                    overview: 'Astronaut wakes up alone.',
                    poster_url: null,
                    backdrop_url: null,
                    vote_average: 8.1,
                    in_library: false,
                    media_item_id: null,
                    has_file: false,
                    reason: 'Watched The Martian',
                  },
                  {
                    tmdb_id: 999002,
                    media_type: 'movies',
                    title: 'Already Owned Film',
                    year: 2025,
                    release_date: '2025-05-01',
                    overview: null,
                    poster_url: null,
                    backdrop_url: null,
                    vote_average: 7.5,
                    in_library: true,
                    media_item_id: 'item-owned',
                    has_file: true,
                    reason: 'Watched Interstellar',
                  },
                ],
              },
            ],
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        )
      }
      if (url.endsWith('/api/v1/libraries')) {
        return new Response(
          JSON.stringify([{ id: 'lib-1', name: 'Movies', media_type: 'movies', root_folders: [] }]),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        )
      }
      return new Response(JSON.stringify([]), { status: 200, headers: { 'Content-Type': 'application/json' } })
    })
    vi.stubGlobal('fetch', fetchMock)

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/discover', component: DiscoverView },
        { path: '/media/:id', component: { template: '<div />' } },
        { path: '/settings/metadata', component: { template: '<div />' } },
      ],
    })
    await router.push('/discover')
    await router.isReady()

    const wrapper = mount(DiscoverView, { global: { plugins: [router] } })
    await flushPromises()

    expect(wrapper.text()).toContain('Plex Synced')
    expect(wrapper.text()).toContain('Project Hail Mary')
    expect(wrapper.text()).toContain('Watched The Martian')
    expect(wrapper.text()).toContain('Already Owned Film')

    // Toggle "Hide titles already on disk"
    const checkbox = wrapper.find('input[type="checkbox"]')
    await checkbox.setValue(true)
    await flushPromises()

    expect(wrapper.text()).toContain('Project Hail Mary')
    expect(wrapper.text()).not.toContain('Already Owned Film')

    // Click unowned poster opens AddMediaModal
    const posterBtn = wrapper.findAll('button').find((b) => b.text().includes('Project Hail Mary'))
    expect(posterBtn).toBeDefined()
    await posterBtn!.trigger('click')
    await flushPromises()

    expect(wrapper.find('[role="dialog"]').exists()).toBe(true)
    wrapper.unmount()
  })
})

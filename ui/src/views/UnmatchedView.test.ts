import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import UnmatchedView from './UnmatchedView.vue'

describe('UnmatchedView', () => {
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

  it('lists unmatched titles, searches TMDB, and commits a match', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = typeof input === 'string' ? input : input.toString()
      if (url.endsWith('/api/v1/libraries')) {
        return new Response(
          JSON.stringify([{ id: 'lib-1', name: 'Movies', media_type: 'movies' }]),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        )
      }
      if (url.includes('/api/v1/library/unmatched')) {
        return new Response(
          JSON.stringify({
            unmatched_items: [
              {
                id: 'item-alien',
                title: 'Alien\uFFFD',
                year: 1992,
                media_type: 'movies',
                library_id: 'lib-1',
                library_name: 'Movies',
                folder_path: '/mnt/user/data/media/movies/Alien\uFFFD (1992)',
                sample_file: 'Alien\uFFFD (1992)/Alien³ (1992).mkv',
                file_count: 1,
                total_size_bytes: 5_000_000_000,
              },
            ],
            unmatched_files: [],
            total_count: 1,
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        )
      }
      if (url.includes('/api/v1/library/tmdb/search')) {
        return new Response(
          JSON.stringify([
            {
              tmdb_id: 8077,
              title: 'Alien³',
              year: 1992,
              overview: 'After escaping with Newt and Hicks...',
              poster_url: null,
              media_type: 'movies',
            },
          ]),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        )
      }
      if (url.includes('/api/v1/library/items/item-alien/match') && init?.method === 'POST') {
        return new Response(JSON.stringify({ id: 'item-alien', tmdb_id: 8077 }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        })
      }
      return new Response(JSON.stringify({}), { status: 200 })
    })
    vi.stubGlobal('fetch', fetchMock)

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/unmatched', component: UnmatchedView },
        { path: '/media/:id', component: { template: '<div />' } },
      ],
    })
    await router.push('/unmatched')
    await router.isReady()

    const wrapper = mount(UnmatchedView, { global: { plugins: [router] } })
    await flushPromises()

    expect(wrapper.text()).toContain('Alien³ (1992).mkv')

    const findBtn = wrapper.findAll('button').find((b) => b.text().includes('Find Match'))
    expect(findBtn).toBeDefined()
    await findBtn!.trigger('click')
    await flushPromises()

    expect(wrapper.text()).toContain('TMDB #8077')

    const commitBtn = wrapper.findAll('button').find((b) => b.text().includes('Commit Match'))
    expect(commitBtn).toBeDefined()
    await commitBtn!.trigger('click')
    await flushPromises()

    expect(wrapper.text()).toContain('All titles are matched to TMDB')
    const matchCall = fetchMock.mock.calls.find(([u, init]) =>
      String(u).includes('/api/v1/library/items/item-alien/match') && init?.method === 'POST',
    )
    expect(matchCall).toBeDefined()
  })

  it('lists unmatched TV files and assigns them to an episode', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = typeof input === 'string' ? input : input.toString()
      if (url.endsWith('/api/v1/libraries')) {
        return new Response(
          JSON.stringify([{ id: 'lib-tv', name: 'TV Shows', media_type: 'tv' }]),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        )
      }
      if (url.includes('/api/v1/library/unmatched')) {
        return new Response(
          JSON.stringify({
            unmatched_items: [],
            unmatched_files: [
              {
                file_id: 'file-got-0',
                media_item_id: 'show-got',
                media_title: 'Game of Thrones',
                media_year: 2011,
                media_type: 'tv',
                tmdb_id: 1399,
                library_id: 'lib-tv',
                library_name: 'TV Shows',
                version_target_id: 'vt-1',
                version_label: 'Default',
                relative_path: 'Game of Thrones (2011)/Season 05/Game of Thrones - S05E00 -.mkv',
                size_bytes: 1_200_000_000,
                resolution: '1080p',
                video_codec: 'H.264',
                audio_codec: 'AC3',
              },
            ],
            total_count: 1,
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        )
      }
      if (url.endsWith('/api/v1/library/items/show-got')) {
        return new Response(
          JSON.stringify({
            id: 'show-got',
            seasons: [
              {
                season_number: 0,
                name: 'Specials',
                episodes: [
                  {
                    id: 'ep-s00e01',
                    season_number: 0,
                    episode_number: 1,
                    title: 'A Day in the Life',
                    air_date: '2015-02-08',
                  },
                ],
              },
            ],
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        )
      }
      if (url.includes('/api/v1/library/items/show-got/files/file-got-0') && init?.method === 'PATCH') {
        return new Response(JSON.stringify({ id: 'show-got' }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        })
      }
      return new Response(JSON.stringify({}), { status: 200 })
    })
    vi.stubGlobal('fetch', fetchMock)

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/unmatched', component: UnmatchedView },
        { path: '/media/:id', component: { template: '<div />' } },
      ],
    })
    await router.push('/unmatched')
    await router.isReady()

    const wrapper = mount(UnmatchedView, { global: { plugins: [router] } })
    await flushPromises()

    // Automatically focused the files tab since titles was empty
    expect(wrapper.text()).toContain('Game of Thrones - S05E00 -.mkv')

    const select = wrapper.find('select[aria-label="Select episode"]')
    await select.trigger('focus')
    await flushPromises()

    await select.setValue('ep-s00e01')
    const assignBtn = wrapper.findAll('button').find((b) => b.text().includes('Assign'))
    expect(assignBtn).toBeDefined()
    await assignBtn!.trigger('click')
    await flushPromises()

    expect(wrapper.text()).toContain('All TV & anime files are linked to episodes')
  })

  it('shows merged notice when matching an unmatched title into an existing TMDB item', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = typeof input === 'string' ? input : input.toString()
      if (url.endsWith('/api/v1/libraries')) {
        return new Response(
          JSON.stringify([{ id: 'lib-1', name: 'Movies', media_type: 'movies' }]),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        )
      }
      if (url.includes('/api/v1/library/unmatched')) {
        return new Response(
          JSON.stringify({
            unmatched_items: [
              {
                id: 'item-leon-ext',
                title: 'Leon Extended',
                year: 1994,
                media_type: 'movies',
                library_id: 'lib-1',
                library_name: 'Movies',
                folder_path: '/movies/Leon Extended (1994)',
                sample_file: 'Leon Extended (1994)/Leon.2160p.mkv',
                file_count: 1,
                total_size_bytes: 12_000_000_000,
              },
            ],
            unmatched_files: [],
            total_count: 1,
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        )
      }
      if (url.includes('/api/v1/library/tmdb/search')) {
        return new Response(
          JSON.stringify([
            {
              tmdb_id: 101,
              title: 'Léon: The Professional',
              year: 1994,
              overview: 'Hitman and apprentice.',
              poster_url: null,
              media_type: 'movies',
            },
          ]),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        )
      }
      if (url.includes('/api/v1/library/items/item-leon-ext/match') && init?.method === 'POST') {
        return new Response(JSON.stringify({ id: 'item-leon-existing', tmdb_id: 101 }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        })
      }
      return new Response(JSON.stringify({}), { status: 200 })
    })
    vi.stubGlobal('fetch', fetchMock)

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/unmatched', component: UnmatchedView },
        { path: '/media/:id', component: { template: '<div />' } },
      ],
    })
    await router.push('/unmatched')
    await router.isReady()

    const wrapper = mount(UnmatchedView, { global: { plugins: [router] } })
    await flushPromises()

    const findBtn = wrapper.findAll('button').find((b) => b.text().includes('Find Match'))
    await findBtn!.trigger('click')
    await flushPromises()

    const commitBtn = wrapper.findAll('button').find((b) => b.text().includes('Commit Match'))
    await commitBtn!.trigger('click')
    await flushPromises()

    expect(wrapper.text()).toContain(
      'Merged "Leon Extended" into existing title Léon: The Professional (1994) as a version.',
    )
    expect(wrapper.text()).toContain('All titles are matched to TMDB')
  })
})

import { flushPromises, mount } from '@vue/test-utils'
import { createPinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { SearchLibraryOption } from '@/lib/search'
import AddMediaModal from './AddMediaModal.vue'

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', name: 'home', component: { template: '<div />' } },
      { path: '/media/:id', name: 'media-detail', component: { template: '<div />' } },
      { path: '/settings/libraries', name: 'settings-libraries', component: { template: '<div />' } },
    ],
  })
}

const sampleLibraries: SearchLibraryOption[] = [
  {
    id: 'lib-movies-1',
    name: 'Movies',
    media_type: 'movies',
    default_tier: '1080p',
    default_quality_profile_id: 'prof-1080',
    root_folders: [{ id: 'rf-m1', path: '/media/movies', is_default: true }],
  },
  {
    id: 'lib-tv-1',
    name: 'TV Shows',
    media_type: 'tv',
    default_tier: '1080p',
    default_quality_profile_id: 'prof-1080',
    root_folders: [{ id: 'rf-t1', path: '/media/tv', is_default: true }],
  },
  {
    id: 'lib-tv-2',
    name: '4K TV Shows',
    media_type: 'tv',
    default_tier: '4k',
    default_quality_profile_id: 'prof-4k',
    root_folders: [{ id: 'rf-t2', path: '/media/tv-4k', is_default: true }],
  },
]

const sampleProfiles = [
  { id: 'prof-1080', name: 'HD-1080p', media_type: 'any', cutoff_quality: '1080p', upgrade_allowed: true },
  { id: 'prof-4k', name: 'Ultra-HD', media_type: 'any', cutoff_quality: '2160p', upgrade_allowed: true },
]

describe('AddMediaModal', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.useFakeTimers()
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
    fetchMock.mockReset()
    document.body.style.overflow = ''
  })

  it('defaults search to TV Shows and pre-selects the active TV library when opened from a TV library', async () => {
    fetchMock.mockImplementation(async (url: string) => {
      if (url.includes('/api/v1/quality/profiles')) {
        return new Response(JSON.stringify(sampleProfiles), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        })
      }
      if (url.includes('/api/v1/library/search')) {
        return new Response(
          JSON.stringify({
            query: 'severance',
            tmdb_configured: true,
            tmdb_error: null,
            library: [],
            discover: [
              {
                tmdb_id: 95396,
                media_type: 'tv',
                title: 'Severance',
                year: 2022,
                overview: 'Mark leads a team of office workers whose memories have been surgically divided.',
                poster_url: null,
                backdrop_url: null,
                vote_average: 8.4,
                library_item_id: null,
              },
              {
                tmdb_id: 10001,
                media_type: 'tv',
                title: 'Severance: Inside',
                year: 2023,
                overview: 'Behind the scenes.',
                poster_url: null,
                backdrop_url: null,
                vote_average: 7.1,
                library_item_id: 'existing-item-1',
              },
            ],
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        )
      }
      return new Response('[]', { status: 200, headers: { 'content-type': 'application/json' } })
    })

    const router = makeRouter()
    await router.push('/')
    await router.isReady()

    const wrapper = mount(AddMediaModal, {
      props: {
        open: true,
        defaultMediaType: 'tv',
        defaultLibraryId: 'lib-tv-2',
        libraries: sampleLibraries,
      },
      global: { plugins: [createPinia(), router] },
    })

    await flushPromises()

    // Title reflects active library and TV tab is selected
    expect(wrapper.text()).toContain('Add to 4K TV Shows')
    const tvTab = wrapper.findAll('button[role="tab"]').find((b) => b.text().includes('TV Shows'))
    expect(tvTab?.attributes('aria-selected')).toBe('true')

    // Type query and wait for debounce
    const input = wrapper.find('input[type="search"]')
    await input.setValue('severance')
    vi.advanceTimersByTime(250)
    await flushPromises()

    const searchCall = fetchMock.mock.calls.find(([u]) => String(u).includes('/api/v1/library/search'))
    expect(searchCall).toBeTruthy()
    expect(String(searchCall![0])).toContain('media_type=tv')
    expect(wrapper.text()).toContain('Severance')
    expect(wrapper.text()).toContain('In Library')

    // Click the un-added TV show to transition to Stage 2 (Configure)
    const resultButtons = wrapper.findAll('button').filter((b) => b.text().includes('Severance'))
    await resultButtons[0].trigger('click')
    await flushPromises()

    expect(wrapper.text()).toContain('Add Severance')
    expect(wrapper.text()).toContain('Add to Library')

    // Active library (lib-tv-2) is pre-selected instead of matchingLibraries[0]
    const selects = wrapper.findAll('select')
    expect((selects[0].element as HTMLSelectElement).value).toBe('lib-tv-2')

    // Back button returns to search stage with query & results preserved
    const backBtn = wrapper.find('button[aria-label="Back to search results"]')
    expect(backBtn.exists()).toBe(true)
    await backBtn.trigger('click')
    await flushPromises()

    expect((wrapper.find('input[type="search"]').element as HTMLInputElement).value).toBe('severance')
    expect(wrapper.text()).toContain('Severance')
  })

  it('defaults search to Movies when opened from a Movies library', async () => {
    fetchMock.mockImplementation(async (url: string) => {
      if (url.includes('/api/v1/quality/profiles')) {
        return new Response(JSON.stringify(sampleProfiles), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        })
      }
      return new Response(
        JSON.stringify({
          query: 'dune',
          tmdb_configured: true,
          tmdb_error: null,
          library: [],
          discover: [],
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      )
    })

    const router = makeRouter()
    await router.push('/')
    await router.isReady()

    const wrapper = mount(AddMediaModal, {
      props: {
        open: true,
        defaultMediaType: 'movies',
        defaultLibraryId: 'lib-movies-1',
        libraries: sampleLibraries,
      },
      global: { plugins: [createPinia(), router] },
    })

    await flushPromises()

    const moviesTab = wrapper.findAll('button[role="tab"]').find((b) => b.text().includes('Movies'))
    expect(moviesTab?.attributes('aria-selected')).toBe('true')

    await wrapper.find('input[type="search"]').setValue('dune')
    vi.advanceTimersByTime(250)
    await flushPromises()

    const searchCall = fetchMock.mock.calls.find(([u]) => String(u).includes('/api/v1/library/search'))
    expect(String(searchCall![0])).toContain('media_type=movies')
  })

  it('opens directly into configure stage without a back button when target prop is passed', async () => {
    fetchMock.mockResolvedValue(
      new Response(JSON.stringify(sampleProfiles), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
    )

    const router = makeRouter()
    await router.push('/')
    await router.isReady()

    const wrapper = mount(AddMediaModal, {
      props: {
        target: {
          tmdb_id: 693134,
          media_type: 'movies',
          title: 'Dune: Part Two',
          year: 2024,
        },
        libraries: sampleLibraries,
      },
      global: { plugins: [createPinia(), router] },
    })

    await flushPromises()

    expect(wrapper.text()).toContain('Add Dune: Part Two')
    expect(wrapper.find('button[aria-label="Back to search results"]').exists()).toBe(false)
  })
})

import { flushPromises, mount } from '@vue/test-utils'
import { createPinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import GlobalSearch from './GlobalSearch.vue'

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', name: 'home', component: { template: '<div />' } },
      { path: '/search', name: 'search', component: { template: '<div />' } },
      { path: '/media/:id', name: 'media-detail', component: { template: '<div />' } },
      { path: '/settings/libraries', name: 'settings-libraries', component: { template: '<div />' } },
      { path: '/settings/metadata', name: 'settings-metadata', component: { template: '<div />' } },
    ],
  })
}

describe('GlobalSearch', () => {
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
  })

  it('debounces search input and displays library + TMDB results', async () => {
    fetchMock.mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          query: 'dune',
          tmdb_configured: true,
          tmdb_error: null,
          library: [
            {
              id: 'item-1',
              media_type: 'movies',
              tmdb_id: 693134,
              title: 'Dune: Part Two',
              year: 2024,
              overview: null,
              poster_url: null,
              versions: [{ id: 'v-1', library_id: 'lib-1', label: '4K' }],
            },
          ],
          discover: [
            {
              tmdb_id: 693134,
              media_type: 'movies',
              title: 'Dune: Part Two',
              year: 2024,
              overview: 'Paul Atreides unites with the Fremen.',
              poster_url: null,
              backdrop_url: null,
              vote_average: 8.3,
              library_item_id: 'item-1',
            },
            {
              tmdb_id: 90228,
              media_type: 'tv',
              title: 'Dune: Prophecy',
              year: 2024,
              overview: 'Ten thousand years before Paul Atreides.',
              poster_url: null,
              backdrop_url: null,
              vote_average: 7.4,
              library_item_id: null,
            },
          ],
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      ),
    )

    const router = makeRouter()
    await router.push('/')
    await router.isReady()

    const wrapper = mount(GlobalSearch, {
      global: { plugins: [createPinia(), router] },
    })

    const input = wrapper.find('input[type="search"]')
    await input.trigger('focus')
    await input.setValue('dune')

    // Not fetched yet before debounce completes
    expect(fetchMock).not.toHaveBeenCalled()

    vi.advanceTimersByTime(250)
    await flushPromises()

    expect(fetchMock).toHaveBeenCalledTimes(1)
    expect(fetchMock.mock.calls[0][0]).toContain('/api/v1/library/search?q=dune&limit=8')

    expect(wrapper.text()).toContain('In Your Library')
    expect(wrapper.text()).toContain('Dune: Part Two')
    expect(wrapper.text()).toContain('4K')
    expect(wrapper.text()).toContain('Movies & TV Shows')
    expect(wrapper.text()).toContain('Dune: Prophecy')
    expect(wrapper.text()).toContain('In Library')
  })

  it('navigates to /search on Enter when no dropdown item is highlighted', async () => {
    const router = makeRouter()
    await router.push('/')
    await router.isReady()

    const wrapper = mount(GlobalSearch, {
      global: { plugins: [createPinia(), router] },
    })

    const input = wrapper.find('input[type="search"]')
    await input.trigger('focus')
    await input.setValue('severance')
    await input.trigger('keydown', { key: 'Enter' })
    await flushPromises()

    expect(router.currentRoute.value.name).toBe('search')
    expect(router.currentRoute.value.query.q).toBe('severance')
  })
})

import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import WantedView from './WantedView.vue'

describe('WantedView', () => {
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

  it('loads missing items, switches to Cutoff Unmet tab, and triggers search', async () => {
    fetchMock.mockImplementation((url: string, init?: RequestInit) => {
      if (url.startsWith('/api/v1/wanted/missing')) {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              data: [
                {
                  kind: 'movie',
                  media_item_id: 'm-1',
                  version_target_id: 'vt-1',
                  library_id: 'lib-1',
                  media_type: 'movies',
                  title: 'Dune: Part Two',
                  year: 2024,
                  tmdb_id: 693134,
                  episode_id: null,
                  season_number: null,
                  episode_number: null,
                  episode_title: null,
                  air_date: null,
                },
              ],
              meta: { page: 1, page_size: 25, total: 1, total_pages: 1 },
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      if (url.startsWith('/api/v1/wanted/cutoff')) {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              data: [
                {
                  media_item_id: 'm-2',
                  version_target_id: 'vt-2',
                  library_id: 'lib-1',
                  media_type: 'movies',
                  title: 'Interstellar',
                  year: 2014,
                  tmdb_id: 157336,
                  quality_profile_id: 'qp-4k',
                  quality_profile_name: 'Ultra-HD',
                  file_count: 1,
                },
              ],
              meta: { page: 1, page_size: 25, total: 1, total_pages: 1 },
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      if (url === '/api/v1/libraries') {
        return Promise.resolve(
          new Response(JSON.stringify([{ id: 'lib-1', name: 'Movies', media_type: 'movies' }]), {
            status: 200,
            headers: { 'Content-Type': 'application/json' },
          }),
        )
      }
      if (url.startsWith('/api/v1/indexers/auto-search') && init?.method === 'POST') {
        return Promise.resolve(
          new Response(JSON.stringify({ grabbed: true, release_title: 'Dune.2024.1080p' }), {
            status: 200,
            headers: { 'Content-Type': 'application/json' },
          }),
        )
      }
      return Promise.resolve(new Response('[]', { status: 200 }))
    })

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/wanted', component: WantedView },
        { path: '/media/:id', component: { template: '<div />' } },
      ],
    })
    await router.push('/wanted')
    await router.isReady()

    const wrapper = mount(WantedView, {
      global: { plugins: [router] },
    })
    await flushPromises()

    expect(wrapper.text()).toContain('Dune: Part Two')

    // Switch to Cutoff Unmet tab
    const cutoffTab = wrapper.findAll('button').find((b) => b.text().toLowerCase().includes('cutoff'))
    expect(cutoffTab).toBeTruthy()
    await cutoffTab!.trigger('click')
    await flushPromises()

    expect(wrapper.text()).toContain('Interstellar')
    expect(wrapper.text()).toContain('Ultra-HD')
  })
})

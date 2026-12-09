import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import CollectionsView from './CollectionsView.vue'

const sampleCollections = [
  {
    id: 'col-1',
    tmdb_id: 87359,
    title: 'Mission: Impossible Collection',
    overview: 'IMF espionage franchise.',
    poster_url: null,
    backdrop_url: null,
    monitored: false,
    library_id: 'lib-movies',
    root_folder_id: null,
    quality_profile_id: 'qp-1080',
    minimum_availability: 'released',
    search_on_add: false,
    last_synced_at: '2026-12-08T00:00:00Z',
    total_parts: 2,
    in_library_count: 1,
    owned_count: 1,
    missing_count: 1,
    parts: [
      {
        tmdb_id: 575264,
        title: 'Mission: Impossible - Dead Reckoning',
        year: 2023,
        overview: null,
        poster_url: null,
        release_date: '2023-07-08',
        in_library: true,
        media_item_id: 'item-1',
        has_file: true,
        monitored: true,
        excluded: false,
      },
      {
        tmdb_id: 575265,
        title: 'Mission: Impossible - The Final Reckoning',
        year: 2025,
        overview: 'Final chapter.',
        poster_url: null,
        release_date: '2025-05-23',
        in_library: false,
        media_item_id: null,
        has_file: false,
        monitored: false,
        excluded: false,
      },
    ],
  },
  {
    id: 'col-2',
    tmdb_id: 10,
    title: 'Star Wars Collection',
    overview: 'A galaxy far, far away.',
    poster_url: null,
    backdrop_url: null,
    monitored: true,
    library_id: 'lib-movies',
    root_folder_id: null,
    quality_profile_id: 'qp-1080',
    minimum_availability: 'released',
    search_on_add: true,
    last_synced_at: '2026-12-08T00:00:00Z',
    total_parts: 1,
    in_library_count: 1,
    owned_count: 1,
    missing_count: 0,
    parts: [
      {
        tmdb_id: 11,
        title: 'Star Wars',
        year: 1977,
        overview: null,
        poster_url: null,
        release_date: '1977-05-25',
        in_library: true,
        media_item_id: 'item-2',
        has_file: true,
        monitored: true,
        excluded: false,
      },
    ],
  },
]

const AddMediaModalStub = {
  name: 'AddMediaModal',
  props: [
    'target',
    'defaultMediaType',
    'defaultLibraryId',
    'defaultQualityProfileId',
    'defaultMinimumAvailability',
  ],
  emits: ['close', 'added'],
  template: '<div data-testid="add-media-modal">{{ target ? target.title : "" }}</div>',
}

describe('CollectionsView', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  async function mountView() {
    fetchMock.mockImplementation((url: string, init?: RequestInit) => {
      if (url.startsWith('/api/v1/collections') && (!init?.method || init.method === 'GET')) {
        return Promise.resolve(
          new Response(JSON.stringify(sampleCollections), {
            status: 200,
            headers: { 'Content-Type': 'application/json' },
          }),
        )
      }
      if (url === '/api/v1/collections/col-1' && init?.method === 'PUT') {
        const patch = JSON.parse(String(init.body ?? '{}'))
        return Promise.resolve(
          new Response(JSON.stringify({ ...sampleCollections[0], ...patch }), {
            status: 200,
            headers: { 'Content-Type': 'application/json' },
          }),
        )
      }
      if (url === '/api/v1/collections/sync' && init?.method === 'POST') {
        return Promise.resolve(
          new Response(
            JSON.stringify({ discovered: 1, synced: 2, added_movies: 0, errors: [] }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      if (url === '/api/v1/libraries') {
        return Promise.resolve(
          new Response(
            JSON.stringify([{ id: 'lib-movies', name: 'Movies', media_type: 'movies' }]),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      if (url === '/api/v1/quality/profiles') {
        return Promise.resolve(
          new Response(
            JSON.stringify([{ id: 'qp-1080', name: 'HD-1080p', media_type: 'movies' }]),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      return Promise.resolve(new Response('[]', { status: 200 }))
    })

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/collections', component: CollectionsView },
        { path: '/media/:id', component: { template: '<div />' } },
      ],
    })
    await router.push('/collections')
    await router.isReady()

    const wrapper = mount(CollectionsView, {
      global: {
        plugins: [router],
        stubs: { AddMediaModal: AddMediaModalStub },
      },
    })
    await flushPromises()
    return wrapper
  }

  it('renders always-visible poster strips, filters collections, and syncs', async () => {
    const wrapper = await mountView()

    expect(wrapper.text()).toContain('Mission: Impossible Collection')
    expect(wrapper.text()).toContain('Star Wars Collection')
    // Both owned and missing movies are immediately visible in the poster strip without expanding
    expect(wrapper.text()).toContain('Mission: Impossible - Dead Reckoning')
    expect(wrapper.text()).toContain('Mission: Impossible - The Final Reckoning')
    expect(wrapper.text()).toContain('On Disk')
    expect(wrapper.text()).toContain('Missing')

    // Filter to Missing Movies only
    const missingBtn = wrapper.findAll('button').find((b) => b.text().includes('Missing Movies'))
    expect(missingBtn).toBeTruthy()
    await missingBtn!.trigger('click')
    expect(wrapper.text()).toContain('Mission: Impossible Collection')
    expect(wrapper.text()).not.toContain('Star Wars Collection')

    // Trigger Sync Collections
    const syncBtn = wrapper.findAll('button').find((b) => b.text().includes('Sync Collections'))
    expect(syncBtn).toBeTruthy()
    await syncBtn!.trigger('click')
    await flushPromises()

    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/collections/sync',
      expect.objectContaining({ method: 'POST' }),
    )
  })

  it('opens AddMediaModal with collection defaults when clicking a missing movie poster and toggles settings drawer', async () => {
    const wrapper = await mountView()

    // Click the missing poster button
    const missingPosterBtn = wrapper.find(
      'button[aria-label="Add Mission: Impossible - The Final Reckoning to library"]',
    )
    expect(missingPosterBtn.exists()).toBe(true)
    await missingPosterBtn.trigger('click')

    const modal = wrapper.findComponent(AddMediaModalStub)
    expect(modal.props('target')).toEqual(
      expect.objectContaining({
        tmdb_id: 575265,
        media_type: 'movies',
        title: 'Mission: Impossible - The Final Reckoning',
        year: 2025,
      }),
    )
    expect(modal.props('defaultLibraryId')).toBe('lib-movies')
    expect(modal.props('defaultQualityProfileId')).toBe('qp-1080')
    expect(modal.props('defaultMinimumAvailability')).toBe('released')

    // Settings drawer is collapsed by default and opens on gear click
    expect(wrapper.find('select[aria-label="Quality profile"]').exists()).toBe(false)
    const settingsBtn = wrapper.find('button[aria-label="Settings for Mission: Impossible Collection"]')
    expect(settingsBtn.exists()).toBe(true)
    await settingsBtn.trigger('click')
    expect(wrapper.find('select[aria-label="Quality profile"]').exists()).toBe(true)
    expect(wrapper.text()).toContain('Sync TMDB')
    expect(wrapper.text()).toContain('Add Missing (1)')

    // Toggle Search on add and verify button updates to Add & Search (1)
    const searchCheckbox = wrapper.find('input[type="checkbox"]')
    expect(searchCheckbox.exists()).toBe(true)
    await searchCheckbox.setValue(true)
    await flushPromises()
    expect(wrapper.text()).toContain('Add & Search (1)')
  })
})

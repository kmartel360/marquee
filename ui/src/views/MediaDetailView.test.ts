import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import MediaDetailView from './MediaDetailView.vue'

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', name: 'home', component: { template: '<div />' } },
      { path: '/search', name: 'search', component: { template: '<div />' } },
      { path: '/media/:id', name: 'media-detail', component: MediaDetailView },
    ],
  })
}

const MOCK_MOVIE = {
  id: 'movie-1',
  media_type: 'movies',
  tmdb_id: 693134,
  tvdb_id: null,
  imdb_id: 'tt15239678',
  title: 'Dune: Part Two',
  year: 2024,
  overview: 'Paul Atreides unites with the Fremen.',
  poster_url: 'https://image.tmdb.org/t/p/w500/dune2.jpg',
  backdrop_url: 'https://image.tmdb.org/t/p/w1280/dune2-bg.jpg',
  runtime_mins: 166,
  genres: ['Science Fiction', 'Adventure'],
  content_rating: 'PG-13',
  status: 'released',
  versions: [
    {
      id: 'v-4k',
      library_id: 'lib-4k',
      label: '4K UHD',
      folder_path: '/media/movies-4k/Dune Part Two (2024)',
      monitored: true,
      edition: 'IMAX',
      files: [
        {
          id: 'f-1',
          episode_id: null,
          relative_path: 'Dune.Part.Two.2024.2160p.REMUX.mkv',
          size_bytes: 70 * 1024 * 1024 * 1024,
          resolution: '2160p',
          video_codec: 'HEVC',
          hdr_format: 'DV HDR10',
          audio_codec: 'TrueHD Atmos',
          audio_channels: '7.1',
          release_group: 'FraMeSToR',
          quality_source: 'REMUX',
        },
      ],
    },
    {
      id: 'v-1080',
      library_id: 'lib-1080',
      label: '1080p',
      folder_path: '/media/movies/Dune Part Two (2024)',
      monitored: false,
      edition: null,
      files: [
        {
          id: 'f-2',
          episode_id: null,
          relative_path: 'Dune.Part.Two.2024.1080p.WEBDL.mkv',
          size_bytes: 12 * 1024 * 1024 * 1024,
          resolution: '1080p',
          video_codec: 'x264',
          hdr_format: null,
          audio_codec: 'DDP',
          audio_channels: '5.1',
          release_group: 'NTb',
          quality_source: 'WEB-DL',
        },
      ],
    },
  ],
  seasons: [],
}

describe('MediaDetailView', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    setActivePinia(createPinia())
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
    fetchMock.mockImplementation((url: string) => {
      if (url.includes('/api/v1/library/items/movie-1')) {
        return Promise.resolve(
          new Response(JSON.stringify(MOCK_MOVIE), {
            status: 200,
            headers: { 'content-type': 'application/json' },
          }),
        )
      }
      return Promise.resolve(
        new Response(JSON.stringify([]), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        }),
      )
    })
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('renders cinematic backdrop hero, metadata rail, and switches between version tabs', async () => {
    const router = makeRouter()
    await router.push('/media/movie-1')
    await router.isReady()

    const wrapper = mount(MediaDetailView, {
      global: { plugins: [router] },
    })
    await flushPromises()

    // Backdrop & hero details
    expect(wrapper.find('img[alt="Dune: Part Two backdrop"]').exists()).toBe(true)
    expect(wrapper.text()).toContain('Dune: Part Two')
    expect(wrapper.text()).toContain('Available (2 Versions)')
    expect(wrapper.text()).toContain('2h 46m')
    expect(wrapper.text()).toContain('82.00 GB')

    // Default active version is 4K UHD
    expect(wrapper.text()).toContain('Dune.Part.Two.2024.2160p.REMUX.mkv')
    expect(wrapper.text()).not.toContain('Dune.Part.Two.2024.1080p.WEBDL.mkv')

    // Click the 1080p version tab
    const tab1080 = wrapper.findAll('button').find((b) => b.text().includes('1080p'))
    expect(tab1080).toBeTruthy()
    await tab1080!.trigger('click')

    expect(wrapper.text()).toContain('Dune.Part.Two.2024.1080p.WEBDL.mkv')
    expect(wrapper.text()).not.toContain('Dune.Part.Two.2024.2160p.REMUX.mkv')
  })
})

import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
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

const MOCK_SERIES = {
  id: 'tv-1',
  media_type: 'tv',
  tmdb_id: 95396,
  tvdb_id: 371980,
  imdb_id: 'tt11280740',
  title: 'Severance',
  year: 2022,
  overview: 'Mark leads a team of office workers.',
  poster_url: null,
  backdrop_url: null,
  runtime_mins: 50,
  genres: ['Drama', 'Mystery'],
  content_rating: 'TV-MA',
  status: 'continuing',
  versions: [
    {
      id: 'v-tv-4k',
      library_id: 'lib-tv-4k',
      label: '4K UHD',
      folder_path: '/media/tv-4k/Severance (2022)',
      monitored: true,
      edition: null,
      files: [
        {
          id: 'ef-1',
          episode_id: 'ep-s2e1',
          relative_path: 'Season 02/Severance - S02E01.mkv',
          size_bytes: 4 * 1024 * 1024 * 1024,
          resolution: '2160p',
          video_codec: 'HEVC',
          hdr_format: 'DV',
          audio_codec: 'DDP',
          audio_channels: '5.1',
          release_group: 'NTb',
          quality_source: 'WEB-DL',
        },
        {
          id: 'ef-2',
          episode_id: 'ep-s1e1',
          relative_path: 'Season 01/Severance - S01E01.mkv',
          size_bytes: 4 * 1024 * 1024 * 1024,
          resolution: '2160p',
          video_codec: 'HEVC',
          hdr_format: 'DV',
          audio_codec: 'DDP',
          audio_channels: '5.1',
          release_group: 'NTb',
          quality_source: 'WEB-DL',
        },
      ],
    },
  ],
  seasons: [
    {
      id: 's-0',
      season_number: 0,
      name: 'Specials',
      air_date: '2022-03-16',
      episodes: [
        {
          id: 'ep-s0e1',
          season_number: 0,
          episode_number: 1,
          absolute_number: null,
          title: 'The Lexington Letter',
          air_date: '2022-03-16',
          has_file: false,
        },
      ],
    },
    {
      id: 's-1',
      season_number: 1,
      name: 'Season 1',
      air_date: '2022-02-18',
      episodes: [
        {
          id: 'ep-s1e1',
          season_number: 1,
          episode_number: 1,
          absolute_number: null,
          title: 'Good News About Hell',
          air_date: '2022-02-18',
          has_file: true,
        },
      ],
    },
    {
      id: 's-2',
      season_number: 2,
      name: 'Season 2',
      air_date: '2025-01-17',
      episodes: [
        {
          id: 'ep-s2e1',
          season_number: 2,
          episode_number: 1,
          absolute_number: null,
          title: 'Hello, Ms. Cobel',
          air_date: '2025-01-17',
          has_file: true,
        },
        {
          id: 'ep-s2e2',
          season_number: 2,
          episode_number: 2,
          absolute_number: null,
          title: 'Goodbye, Mrs. Selvig',
          air_date: '2025-01-24',
          has_file: false,
        },
      ],
    },
  ],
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
      if (url.includes('/api/v1/library/items/tv-1')) {
        return Promise.resolve(
          new Response(JSON.stringify(MOCK_SERIES), {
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

  it('renders collapsible season accordions, episode filter, and series info for TV shows', async () => {
    const router = makeRouter()
    await router.push('/media/tv-1')
    await router.isReady()

    const wrapper = mount(MediaDetailView, {
      global: { plugins: [router] },
    })
    await flushPromises()

    expect(wrapper.text()).toContain('Severance')
    expect(wrapper.text()).toContain('2 / 3 Episodes On Disk')
    expect(wrapper.text()).toContain('Series Info')
    expect(wrapper.text()).toContain('2 + Specials')

    // Incomplete Season 2 starts expanded, completed Season 1 starts collapsed
    expect(wrapper.text()).toContain('Hello, Ms. Cobel')
    expect(wrapper.text()).toContain('WEB-DL-2160p')
    expect(wrapper.text()).toContain('DV')
    expect(wrapper.text()).toContain('Jan 17, 2025')
    expect(wrapper.find('[title="Season 02/Severance - S02E01.mkv"]').exists()).toBe(true)
    expect(wrapper.text()).not.toContain('Good News About Hell')
    // TV files are shown under their episodes rather than dumped in a top-level file list
    expect(wrapper.find('[title="Season 01/Severance - S01E01.mkv"]').exists()).toBe(false)

    // Filtering to "Missing" hides S02E01 and keeps S02E02
    const missingBtn = wrapper.findAll('button').find((b) => b.text() === 'Missing')
    expect(missingBtn).toBeTruthy()
    await missingBtn!.trigger('click')
    expect(wrapper.text()).not.toContain('Hello, Ms. Cobel')
    expect(wrapper.text()).toContain('Goodbye, Mrs. Selvig')

    // Expanding Season 1 reveals its episodes and their attached files (when filter back to All)
    const allBtn = wrapper.findAll('button').find((b) => b.text() === 'All')
    await allBtn!.trigger('click')
    const s1Header = wrapper.findAll('button').find((b) => b.text().includes('Season 1'))
    await s1Header!.trigger('click')
    expect(wrapper.text()).toContain('Good News About Hell')
    expect(wrapper.find('[title="Season 01/Severance - S01E01.mkv"]').exists()).toBe(true)
  })

  it('offers Auto Search and Interactive Search on movie detail and renders source, age, size, language, quality, and score', async () => {
    const auth = useAuthStore()
    auth.user = {
      id: 'u-1',
      username: 'admin',
      email: 'admin@example.com',
      roles: ['Admin'],
      permissions: ['library.view', 'library.manage', 'queue.manage'],
    } as never

    fetchMock.mockImplementation((url: string) => {
      if (url.includes('/api/v1/library/items/movie-1')) {
        return Promise.resolve(
          new Response(JSON.stringify(MOCK_MOVIE), {
            status: 200,
            headers: { 'content-type': 'application/json' },
          }),
        )
      }
      if (url.includes('/api/v1/downloads/grab')) {
        return Promise.resolve(
          new Response(JSON.stringify({ client_name: 'SABnzbd' }), {
            status: 201,
            headers: { 'content-type': 'application/json' },
          }),
        )
      }
      if (url.includes('/api/v1/indexers/auto-search')) {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              query_used: 'Dune: Part Two',
              profile_name: 'Remux 2160p',
              indexer_statuses: [],
              total_found: 2,
              accepted_count: 1,
              grabbed: {
                title: 'Dune.Part.Two.2024.2160p.REMUX-FraMeSToR',
                indexer_name: 'NZBgeek',
                protocol: 'newznab',
                quality: 'Remux-2160p',
                custom_format_score: 2000,
                size_bytes: 72 * 1024 * 1024 * 1024,
                client_name: 'SABnzbd',
                category: 'marquee-movies',
              },
              message: "Grabbed 'Dune.Part.Two.2024.2160p.REMUX-FraMeSToR' (Remux-2160p) from NZBgeek → SABnzbd.",
            }),
            { status: 200, headers: { 'content-type': 'application/json' } },
          ),
        )
      }
      if (url.includes('/api/v1/indexers/search')) {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              query_used: 'Dune: Part Two',
              profile_id: 'prof-1',
              profile_name: 'Remux 2160p',
              indexer_statuses: [
                {
                  indexer_id: 'idx-1',
                  indexer_name: 'NZBgeek',
                  protocol: 'newznab',
                  status: 'ok',
                  results_count: 1,
                  elapsed_ms: 142,
                  error: null,
                },
              ],
              releases: [
                {
                  release_token: 'tok-1',
                  release: {
                    indexer_id: 'idx-1',
                    indexer_name: 'NZBgeek',
                    protocol: 'newznab',
                    title: 'Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.MULTi.DV.TrueHD.Atmos-FraMeSToR',
                    guid: 'guid-1',
                    download_url: 'https://nzb.example/1?apikey=REDACTED',
                    info_url: 'https://nzb.example/details/1',
                    size_bytes: 72 * 1024 * 1024 * 1024,
                    publish_date: 'Sat, 05 Dec 2026 12:00:00 +0000',
                    age_hours: 48,
                    seeders: null,
                    peers: null,
                    download_volume_factor: null,
                    language: 'English',
                  },
                  parsed: {
                    resolution: '2160p',
                    quality_source: 'REMUX',
                    video_codec: 'HEVC',
                    hdr_format: 'DV',
                    audio_codec: 'TrueHD Atmos',
                    audio_channels: '7.1',
                    edition: null,
                    release_group: 'FraMeSToR',
                    languages: ['Multi'],
                  },
                  quality: 'Remux-2160p',
                  languages: ['English', 'Multi'],
                  indexer_priority: 25,
                  evaluation: {
                    quality: 'Remux-2160p',
                    quality_rank: 0,
                    quality_allowed: true,
                    custom_format_score: 2000,
                    matched_formats: [
                      { id: 'cf-1', name: 'DV HDR10', score: 1500 },
                      { id: 'cf-2', name: 'TrueHD Atmos', score: 500 },
                    ],
                    accepted: true,
                    rejection_reasons: [],
                  },
                  edition_match: true,
                  accepted: true,
                  rejection_reasons: [],
                },
                {
                  release_token: 'tok-2',
                  release: {
                    indexer_id: 'idx-1',
                    indexer_name: 'NZBgeek',
                    protocol: 'newznab',
                    title: 'Dune.Part.Two.2024.720p.HDCAM-BADGRP',
                    guid: 'guid-2',
                    download_url: 'https://nzb.example/2?apikey=REDACTED',
                    info_url: null,
                    size_bytes: 2 * 1024 * 1024 * 1024,
                    publish_date: 'Sat, 05 Dec 2026 10:00:00 +0000',
                    age_hours: 50,
                    seeders: null,
                    peers: null,
                    download_volume_factor: null,
                    language: 'English',
                  },
                  parsed: {
                    resolution: '720p',
                    quality_source: null,
                    video_codec: null,
                    hdr_format: null,
                    audio_codec: null,
                    audio_channels: null,
                    edition: null,
                    release_group: 'BADGRP',
                    languages: ['English'],
                  },
                  quality: 'HDTV-720p',
                  languages: ['English'],
                  indexer_priority: 25,
                  evaluation: {
                    quality: 'HDTV-720p',
                    quality_rank: null,
                    quality_allowed: false,
                    custom_format_score: -10000,
                    matched_formats: [],
                    accepted: false,
                    rejection_reasons: ["Quality 'HDTV-720p' is not allowed in profile 'Remux 2160p'"],
                  },
                  edition_match: false,
                  accepted: false,
                  rejection_reasons: ["Quality 'HDTV-720p' is not allowed in profile 'Remux 2160p'"],
                },
              ],
            }),
            { status: 200, headers: { 'content-type': 'application/json' } },
          ),
        )
      }
      return Promise.resolve(
        new Response(JSON.stringify([]), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        }),
      )
    })

    const router = makeRouter()
    await router.push('/media/movie-1')
    await router.isReady()

    const wrapper = mount(MediaDetailView, {
      global: { plugins: [router] },
    })
    await flushPromises()

    // Open Search menu -> shows both Auto Search and Interactive Search
    const searchBtn = wrapper.findAll('button').find((b) => b.text().trim() === 'Search')
    expect(searchBtn).toBeTruthy()
    await searchBtn!.trigger('click')
    expect(wrapper.text()).toContain('Auto Search')
    expect(wrapper.text()).toContain('Interactive Search')

    // Trigger Auto Search
    const autoBtn = wrapper.findAll('button').find((b) => b.text().includes('Auto Search'))
    await autoBtn!.trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('Grabbed')
    expect(wrapper.text()).toContain('SABnzbd')

    // Re-open Search menu and trigger Interactive Search
    await searchBtn!.trigger('click')
    const interactiveBtn = wrapper
      .findAll('button')
      .find((b) => b.text().includes('Interactive Search'))
    await interactiveBtn!.trigger('click')
    await flushPromises()

    // Verify all requested details render in the modal
    expect(wrapper.text()).toContain('NZB')
    expect(wrapper.text()).toContain('NZBgeek')
    expect(wrapper.text()).toContain('2d')
    expect(wrapper.text()).toContain('72.00 GB')
    expect(wrapper.text()).toContain('English')
    expect(wrapper.text()).toContain('Multi')
    expect(wrapper.text()).toContain('Remux-2160p')
    expect(wrapper.text()).toContain('+2000')
    expect(wrapper.text()).toContain('DV HDR10 +1500')

    // By default, filters by profile (rejected release hidden)
    expect(wrapper.text()).toContain('Matching Profile (1)')
    expect(wrapper.text()).not.toContain('Dune.Part.Two.2024.720p.HDCAM-BADGRP')

    // Clicking "Show All" reveals rejected releases too
    const showAllBtn = wrapper.findAll('button').find((b) => b.text().includes('Show All (2)'))
    expect(showAllBtn).toBeTruthy()
    await showAllBtn!.trigger('click')
    expect(wrapper.text()).toContain('Dune.Part.Two.2024.720p.HDCAM-BADGRP')

    // Grabbing from Interactive Search passes media_item_id and version_target_id for CDH auto-import
    const grabBtn = wrapper.findAll('button').find((b) => b.text().trim() === 'Grab')
    expect(grabBtn).toBeTruthy()
    await grabBtn!.trigger('click')
    await flushPromises()
    const grabCall = fetchMock.mock.calls.find(([u]) => String(u).includes('/api/v1/downloads/grab'))
    expect(grabCall).toBeTruthy()
    const grabBody = JSON.parse(String((grabCall![1] as RequestInit).body))
    expect(grabBody.media_item_id).toBe('movie-1')
    expect(grabBody.version_target_id).toBe('v-4k')
    expect(grabBody.release_token).toBe('tok-1')
  })
})

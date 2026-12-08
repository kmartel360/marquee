import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import IndexersSettings from './IndexersSettings.vue'

describe('IndexersSettings', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('distinguishes Prowlarr-synced indexers from native Marquee indexers', async () => {
    fetchMock
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify([
            {
              id: 'idx-prowlarr',
              name: 'NZBgeek (Prowlarr)',
              protocol: 'newznab',
              base_url: 'http://prowlarr:9696/7/api',
              has_api_key: true,
              categories: [2000, 5000],
              enabled: true,
              priority: 10,
              rate_limit_per_min: 30,
              minimum_seeders: 0,
              tags: ['prowlarr'],
              prowlarr_synced: true,
              seed_ratio_limit: null,
              seed_time_limit_mins: null,
              season_pack_seed_time_mins: null,
              freeleech_mode: 'none',
              skip_stalled_strikes: false,
              total_queries: 5,
              total_failures: 0,
              consecutive_failures: 0,
              avg_response_ms: 120,
              last_error: null,
              backoff_until: null,
              healthy: true,
            },
            {
              id: 'idx-native',
              name: 'DrunkenSlug',
              protocol: 'newznab',
              base_url: 'https://api.drunkenslug.com',
              has_api_key: true,
              categories: [2000, 5000],
              enabled: true,
              priority: 20,
              rate_limit_per_min: 30,
              minimum_seeders: 0,
              tags: [],
              prowlarr_synced: false,
              seed_ratio_limit: null,
              seed_time_limit_mins: null,
              season_pack_seed_time_mins: null,
              freeleech_mode: 'none',
              skip_stalled_strikes: false,
              total_queries: 2,
              total_failures: 0,
              consecutive_failures: 0,
              avg_response_ms: 95,
              last_error: null,
              backoff_until: null,
              healthy: true,
            },
          ]),
          { status: 200, headers: { 'content-type': 'application/json' } },
        ),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify([{ id: 'prof-1', name: 'Remux 2160p' }]), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        }),
      )

    const wrapper = mount(IndexersSettings, {
      global: {
        stubs: {
          RouterLink: { template: '<a><slot /></a>' },
        },
      },
    })
    await flushPromises()

    expect(wrapper.text()).toContain('Prowlarr Synced')
    expect(wrapper.text()).toContain('Native')
    expect(wrapper.text()).toContain('1 indexer synced via Prowlarr')
    expect(wrapper.text()).toContain('1 native to Marquee')
    expect(wrapper.text()).toContain('Manage Prowlarr Sync')
  })

  it('opens the edit modal for an existing indexer and saves updated tracker settings via PUT', async () => {
    const tracker = {
      id: 'idx-private',
      name: 'PrivateTracker',
      protocol: 'torznab',
      base_url: 'http://prowlarr:9696/12/api',
      has_api_key: true,
      categories: [2000, 5000],
      enabled: true,
      enable_rss: true,
      enable_automatic_search: true,
      enable_interactive_search: true,
      priority: 15,
      rate_limit_per_min: 30,
      minimum_seeders: 2,
      tags: ['prowlarr'],
      prowlarr_synced: true,
      seed_ratio_limit: null,
      seed_time_limit_mins: null,
      season_pack_seed_time_mins: null,
      freeleech_mode: 'none',
      skip_stalled_strikes: false,
      total_queries: 1,
      total_failures: 0,
      consecutive_failures: 0,
      avg_response_ms: 80,
      last_error: null,
      backoff_until: null,
      healthy: true,
    }

    fetchMock.mockImplementation(async (url: string, init?: RequestInit) => {
      if (url.endsWith('/api/v1/indexers') && (!init?.method || init.method === 'GET')) {
        return new Response(JSON.stringify([tracker]), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        })
      }
      if (url.endsWith('/api/v1/quality/profiles')) {
        return new Response(JSON.stringify([]), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        })
      }
      if (url.endsWith('/api/v1/indexers/idx-private') && init?.method === 'PUT') {
        return new Response(JSON.stringify(tracker), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        })
      }
      return new Response(JSON.stringify({}), { status: 200 })
    })

    const wrapper = mount(IndexersSettings, {
      global: {
        stubs: {
          RouterLink: { template: '<a><slot /></a>' },
        },
      },
    })
    await flushPromises()

    const editBtn = wrapper.findAll('button').find((b) => b.text().trim() === 'Edit')
    expect(editBtn).toBeDefined()
    await editBtn!.trigger('click')

    expect(wrapper.text()).toContain('Edit Indexer — PrivateTracker')
    expect(wrapper.text()).toContain('Torrent & Private Tracker Rules')

    // Expand Torrent & Private Tracker Rules collapsible section
    const rulesToggle = wrapper
      .findAll('button')
      .find((b) => b.text().includes('Torrent & Private Tracker Rules'))
    expect(rulesToggle).toBeDefined()
    await rulesToggle!.trigger('click')

    await wrapper.find('#idx-ratio').setValue('2.5')
    await wrapper.find('#idx-fl').setValue('prefer')

    const saveBtn = wrapper.findAll('button').find((b) => b.text().trim() === 'Save Changes')
    expect(saveBtn).toBeDefined()
    await saveBtn!.trigger('click')
    await flushPromises()

    const putCall = fetchMock.mock.calls.find(
      ([u, init]) => String(u).endsWith('/api/v1/indexers/idx-private') && init?.method === 'PUT',
    )
    expect(putCall).toBeDefined()
    const body = JSON.parse(String(putCall![1].body))
    expect(body.tags).toEqual(['prowlarr'])
    expect(body.seed_ratio_limit).toBe(2.5)
    expect(body.freeleech_mode).toBe('prefer')
    expect(body.enable_rss).toBe(true)
  })

  it('applies mobile-safe stacking and wrapping classes for long indexer names, URLs, and search errors', async () => {
    const longName = 'UltraLongIndexerNameWithoutSpacesForMobileOverflowVerification2026'
    const longUrl = 'https://prowlarr.internal.example.com/99/api/v1/torznab/very/long/unbroken/path'
    const longErr = 'https://indexer.example.com/api?t=caps&apikey=redacted&reason=connection_refused_timeout'

    fetchMock.mockImplementation(async (url: string, init?: RequestInit) => {
      if (url.endsWith('/api/v1/indexers') && (!init?.method || init.method === 'GET')) {
        return new Response(
          JSON.stringify([
            {
              id: 'idx-long',
              name: longName,
              protocol: 'torznab',
              base_url: longUrl,
              has_api_key: true,
              categories: [2000],
              enabled: true,
              priority: 10,
              rate_limit_per_min: 30,
              minimum_seeders: 1,
              tags: [],
              prowlarr_synced: false,
              seed_ratio_limit: null,
              seed_time_limit_mins: null,
              season_pack_seed_time_mins: null,
              freeleech_mode: 'none',
              skip_stalled_strikes: false,
              total_queries: 12,
              total_failures: 3,
              consecutive_failures: 3,
              avg_response_ms: 420,
              last_error: longErr,
              backoff_until: null,
              healthy: false,
            },
          ]),
          { status: 200, headers: { 'content-type': 'application/json' } },
        )
      }
      if (url.endsWith('/api/v1/quality/profiles')) {
        return new Response(JSON.stringify([{ id: 'prof-1', name: 'Remux 2160p' }]), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        })
      }
      if (url.endsWith('/api/v1/downloads/clients')) {
        return new Response(JSON.stringify([]), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        })
      }
      if (url.endsWith('/api/v1/indexers/search') && init?.method === 'POST') {
        return new Response(
          JSON.stringify({
            query_used: 'Dune',
            profile_name: 'Remux 2160p',
            indexer_statuses: [
              {
                indexer_name: longName,
                protocol: 'torznab',
                status: 'error',
                results_count: 0,
                elapsed_ms: 500,
                error: longErr,
              },
            ],
            releases: [],
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        )
      }
      return new Response(JSON.stringify({}), { status: 200 })
    })

    const wrapper = mount(IndexersSettings, {
      global: {
        stubs: {
          RouterLink: { template: '<a><slot /></a>' },
        },
      },
    })
    await flushPromises()

    // Indexer name and error wrap safely instead of forcing horizontal overflow
    const nameEl = wrapper.findAll('div').find((el) => el.text().trim() === longName)
    expect(nameEl?.classes()).toContain('wrap-anywhere')

    const errEl = wrapper.findAll('div').find((el) => el.text().trim() === `Error: ${longErr}`)
    expect(errEl?.classes()).toContain('wrap-anywhere')

    // Run interactive search to verify status error badge allows wrapping
    const input = wrapper.find('input[placeholder*="Dune"]')
    await input.setValue('Dune')
    const searchBtn = wrapper.findAll('button').find((b) => b.text().includes('Search All Indexers'))
    await searchBtn!.trigger('click')
    await flushPromises()

    const statusBadge = wrapper.findAll('span').find((el) => el.text().includes(longErr))
    expect(statusBadge?.classes()).toContain('max-w-full')
    expect(statusBadge?.classes()).toContain('whitespace-normal')
    expect(statusBadge?.classes()).toContain('wrap-anywhere')
  })
})

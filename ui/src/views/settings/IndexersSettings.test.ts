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
})

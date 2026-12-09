import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import ExternalAppsSettings from './ExternalAppsSettings.vue'

describe('ExternalAppsSettings', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('allows deleting a configured Prowlarr integration with inline confirmation', async () => {
    fetchMock
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            base_url: 'http://prowlarr:9696',
            has_api_key: true,
            sync_indexers: true,
            sync_download_clients: true,
            last_sync_at: '2026-12-06T00:00:00Z',
            last_sync_summary: 'Indexers: 2 added, 0 updated',
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        ),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            cross_seed_webhook_url: 'http://cross-seed:2468/api/webhook',
            has_cross_seed_api_key: true,
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        ),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ removed_indexers: 2 }), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        }),
      )

    const wrapper = mount(ExternalAppsSettings, {
      global: {
        stubs: {
          RouterLink: { template: '<a><slot /></a>' },
        },
      },
    })
    await flushPromises()

    // Default tab leads with Marquee Native API (OpenAPI 3.1 + Homepage widget)
    expect(wrapper.text()).toContain('Marquee Native REST API')
    expect(wrapper.text()).toContain('/api/v1/openapi.json')
    expect(wrapper.text()).toContain('/api/v1/system/summary')

    // Switch to Prowlarr Sync tab
    const prowlarrTab = wrapper.findAll('button').find((b) => b.text().includes('Prowlarr Sync'))
    expect(prowlarrTab).toBeDefined()
    await prowlarrTab!.trigger('click')

    const deleteBtn = wrapper.findAll('button').find((b) => b.text().includes('Delete Integration'))
    expect(deleteBtn).toBeDefined()

    await deleteBtn!.trigger('click')
    expect(wrapper.text()).toContain('Delete Prowlarr integration?')

    const confirmBtn = wrapper.findAll('button').find((b) => b.text().includes('Confirm Delete'))
    expect(confirmBtn).toBeDefined()

    await confirmBtn!.trigger('click')
    await flushPromises()

    expect(fetchMock).toHaveBeenCalledTimes(3)
    expect(fetchMock.mock.calls[2][0]).toBe('/api/v1/indexers/prowlarr')
    expect(fetchMock.mock.calls[2][1]).toMatchObject({ method: 'DELETE' })
    expect(wrapper.text()).toContain('Prowlarr integration deleted and removed 2 synced indexers.')
    expect(wrapper.findAll('button').find((b) => b.text().includes('Delete Integration'))).toBeUndefined()

    // Switch to Cross-Seed tab
    const crossSeedTab = wrapper.findAll('button').find((b) => b.text().includes('Cross-Seed'))
    expect(crossSeedTab).toBeDefined()
    await crossSeedTab!.trigger('click')
    expect(wrapper.text()).toContain('Cross-Seed Webhook')
  })
})

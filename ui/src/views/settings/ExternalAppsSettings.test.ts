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

    const deleteBtn = wrapper.findAll('button').find((b) => b.text().includes('Delete Integration'))
    expect(deleteBtn).toBeDefined()

    await deleteBtn!.trigger('click')
    expect(wrapper.text()).toContain('Delete Prowlarr integration?')

    const confirmBtn = wrapper.findAll('button').find((b) => b.text().includes('Confirm Delete'))
    expect(confirmBtn).toBeDefined()

    await confirmBtn!.trigger('click')
    await flushPromises()

    expect(fetchMock).toHaveBeenCalledTimes(2)
    expect(fetchMock.mock.calls[1][0]).toBe('/api/v1/indexers/prowlarr')
    expect(fetchMock.mock.calls[1][1]).toMatchObject({ method: 'DELETE' })
    expect(wrapper.text()).toContain('Prowlarr integration deleted and removed 2 synced indexers.')
    expect(wrapper.findAll('button').find((b) => b.text().includes('Delete Integration'))).toBeUndefined()
  })
})

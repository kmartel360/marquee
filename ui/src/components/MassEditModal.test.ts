import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import MassEditModal from './MassEditModal.vue'

describe('MassEditModal', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('loads profiles, submits bulk edit with Season Pass + tags, and emits applied', async () => {
    fetchMock.mockImplementation((url: string, init?: RequestInit) => {
      if (url === '/api/v1/quality/profiles') {
        return Promise.resolve(
          new Response(
            JSON.stringify([
              { id: 'qp-tv', name: 'HD-1080p TV', media_type: 'tv' },
              { id: 'qp-movie', name: '4K Movie', media_type: 'movies' },
            ]),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      if (url === '/api/v1/library/items/bulk-edit' && init?.method === 'POST') {
        return Promise.resolve(
          new Response(
            JSON.stringify({ updated_items: 2, updated_targets: 2, deleted_items: 0 }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      return Promise.resolve(new Response('{}', { status: 200 }))
    })

    const wrapper = mount(MassEditModal, {
      props: {
        open: false,
        selectedIds: ['item-1', 'item-2'],
        mediaType: 'tv',
        rootFolders: [{ id: 'rf-1', path: '/data/tv' }],
      },
      global: {
        stubs: { Teleport: true },
      },
    })

    await wrapper.setProps({ open: true })
    await flushPromises()

    // Apply button starts disabled until at least one change is selected
    const applyBtn = () =>
      wrapper.findAll('button').find((b) => b.text().includes('Apply'))
    expect(applyBtn()?.attributes('disabled')).toBeDefined()

    // Select quality profile, Season Pass preset, and tags
    await wrapper.find('#me-profile').setValue('qp-tv')
    await wrapper.find('#me-preset').setValue('latest_season')
    const tagModeSelect = wrapper.findAll('select').find((s) =>
      s.findAll('option').some((o) => o.attributes('value') === 'add'),
    )
    expect(tagModeSelect).toBeTruthy()
    await tagModeSelect!.setValue('add')
    await wrapper.find('input[type="text"], input:not([type])').setValue('anime, favorite')

    expect(applyBtn()?.attributes('disabled')).toBeUndefined()
    await applyBtn()!.trigger('click')
    await flushPromises()

    const bulkCall = fetchMock.mock.calls.find(
      ([url, init]) => url === '/api/v1/library/items/bulk-edit' && init?.method === 'POST',
    )
    expect(bulkCall).toBeTruthy()
    const payload = JSON.parse(String(bulkCall![1].body))
    expect(payload.media_item_ids).toEqual(['item-1', 'item-2'])
    expect(payload.quality_profile_id).toBe('qp-tv')
    expect(payload.monitor_preset).toBe('latest_season')
    expect(payload.tag_mode).toBe('add')
    expect(payload.tags).toEqual(['anime', 'favorite'])
    expect(wrapper.emitted('applied')).toBeTruthy()
  })
})

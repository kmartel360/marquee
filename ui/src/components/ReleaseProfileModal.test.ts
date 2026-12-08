import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import ReleaseProfileModal from './ReleaseProfileModal.vue'

describe('ReleaseProfileModal', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('validates required inputs and creates a new release profile', async () => {
    fetchMock.mockResolvedValue(
      new Response(JSON.stringify({ id: 'rp-1', name: 'Anime Guard' }), {
        status: 201,
        headers: { 'Content-Type': 'application/json' },
      }),
    )

    const wrapper = mount(ReleaseProfileModal, {
      props: {
        open: true,
        profile: null,
        indexers: [{ id: 'idx-1', name: 'Nyaa', protocol: 'torznab' }],
      },
    })

    const submitBtn = () =>
      wrapper.findAll('button').find((b) => b.text().includes('Create Profile'))

    // Submitting blank form shows validation error without calling fetch
    await submitBtn()!.trigger('click')
    expect(wrapper.text()).toContain('Profile name is required.')
    expect(fetchMock).not.toHaveBeenCalled()

    // Name without terms shows term error
    await wrapper.find('#rp-name').setValue('Anime Guard')
    await submitBtn()!.trigger('click')
    expect(wrapper.text()).toContain('Add at least one Must Contain or Must Not Contain term.')
    expect(fetchMock).not.toHaveBeenCalled()

    // Fill valid Must Contain, Must Not Contain, indexer, and tags
    await wrapper.find('#rp-required').setValue('SubsPlease\n/erai[-.]raws/i')
    await wrapper.find('#rp-ignored').setValue('KORSUB, /\\bHC\\b/')
    await wrapper.find('#rp-indexer').setValue('idx-1')
    await wrapper.find('#rp-tags').setValue('anime, subbed')

    await submitBtn()!.trigger('click')
    await flushPromises()

    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/indexers/release-profiles',
      expect.objectContaining({ method: 'POST' }),
    )
    const payload = JSON.parse(String(fetchMock.mock.calls[0][1].body))
    expect(payload).toEqual({
      name: 'Anime Guard',
      enabled: true,
      required: ['SubsPlease', '/erai[-.]raws/i'],
      ignored: ['KORSUB', '/\\bHC\\b/'],
      indexer_id: 'idx-1',
      tags: ['anime', 'subbed'],
    })
    expect(wrapper.emitted('saved')).toBeTruthy()
  })

  it('populates fields and issues PUT when editing an existing release profile', async () => {
    fetchMock.mockResolvedValue(
      new Response(JSON.stringify({ id: 'rp-9', name: 'Updated Guard' }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      }),
    )

    const wrapper = mount(ReleaseProfileModal, {
      props: {
        open: true,
        profile: {
          id: 'rp-9',
          name: 'Original Guard',
          enabled: true,
          required: ['x265'],
          ignored: ['CAM'],
          indexer_id: null,
          tags: ['4k'],
        },
        indexers: [],
      },
    })

    expect((wrapper.find('#rp-name').element as HTMLInputElement).value).toBe('Original Guard')
    await wrapper.find('#rp-name').setValue('Updated Guard')

    const saveBtn = wrapper.findAll('button').find((b) => b.text().includes('Save Changes'))
    expect(saveBtn).toBeTruthy()
    await saveBtn!.trigger('click')
    await flushPromises()

    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/indexers/release-profiles/rp-9',
      expect.objectContaining({ method: 'PUT' }),
    )
    expect(wrapper.emitted('saved')).toBeTruthy()
  })
})

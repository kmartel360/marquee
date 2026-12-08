import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { GlobalSizeLimits } from '@/lib/quality'
import FileSizeLimitsTab from './FileSizeLimitsTab.vue'

function makeLimits(preset = 'trash'): GlobalSizeLimits {
  return {
    preset,
    tiers: [
      { name: 'Remux-2160p', min_mb_per_min: 187.4, max_mb_per_min: null },
      { name: 'Bluray-1080p', min_mb_per_min: 50.8, max_mb_per_min: 255 },
      { name: 'WEBDL-1080p', min_mb_per_min: 12.5, max_mb_per_min: 137.3 },
    ],
  }
}

describe('FileSizeLimitsTab', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.restoreAllMocks()
    fetchMock.mockReset()
  })

  it('clearly indicates the active strategy and applies the Dictionarry / Relaxed preset', async () => {
    const relaxedResponse: GlobalSizeLimits = {
      preset: 'relaxed',
      tiers: [
        { name: 'Remux-2160p', min_mb_per_min: 60, max_mb_per_min: null },
        { name: 'Bluray-1080p', min_mb_per_min: 5, max_mb_per_min: null },
        { name: 'WEBDL-1080p', min_mb_per_min: 4, max_mb_per_min: null },
      ],
    }

    fetchMock.mockResolvedValueOnce(
      new Response(JSON.stringify(relaxedResponse), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      }),
    )

    const wrapper = mount(FileSizeLimitsTab, {
      props: { sizeLimits: makeLimits('trash') },
    })

    expect(wrapper.get('[data-testid="active-size-strategy"]').text()).toContain('TRaSH Recommended')
    expect(wrapper.get('[data-preset-card="trash"]').attributes('aria-pressed')).toBe('true')
    expect(wrapper.get('[data-preset-card="relaxed"]').attributes('aria-pressed')).toBe('false')

    await wrapper.get('[data-preset-card="relaxed"]').trigger('click')
    await flushPromises()

    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/quality/size-limits/preset',
      expect.objectContaining({
        method: 'POST',
        body: JSON.stringify({ preset: 'relaxed' }),
      }),
    )
    expect(wrapper.get('[data-testid="active-size-strategy"]').text()).toContain('Dictionarry / CF-Driven')
    expect(wrapper.get('[data-preset-card="relaxed"]').attributes('aria-pressed')).toBe('true')
  })

  it('switches to Custom (Power User) mode and saves exact decimal MB/min limits', async () => {
    fetchMock.mockImplementationOnce(async (_url, init) => {
      return new Response(String(init?.body ?? '{}'), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      })
    })

    const wrapper = mount(FileSizeLimitsTab, {
      props: { sizeLimits: makeLimits('balanced') },
    })

    await wrapper.get('[data-preset-card="custom"]').trigger('click')
    await flushPromises()

    expect(wrapper.get('[data-preset-card="custom"]').attributes('aria-pressed')).toBe('true')
    expect(wrapper.get('[data-testid="active-size-strategy"]').text()).toContain('Custom (Power User)')
    expect(wrapper.text()).toContain('Power User: Exact MB/min Table')

    const minInput = wrapper.get('input[aria-label="1080p Blu-ray Min (MB/min)"]')
    await minInput.setValue('22.5')
    await flushPromises()

    const saveBtn = wrapper
      .findAll('button')
      .find((b) => b.text().includes('Save Custom Limits'))
    expect(saveBtn).toBeDefined()
    await saveBtn!.trigger('click')
    await flushPromises()

    expect(fetchMock).toHaveBeenCalledWith(
      '/api/v1/quality/size-limits',
      expect.objectContaining({ method: 'PUT' }),
    )
    const sent = JSON.parse(String(fetchMock.mock.calls[0][1].body)) as GlobalSizeLimits
    expect(sent.preset).toBe('custom')
    expect(sent.tiers.find((t) => t.name === 'Bluray-1080p')?.min_mb_per_min).toBe(22.5)
  })
})

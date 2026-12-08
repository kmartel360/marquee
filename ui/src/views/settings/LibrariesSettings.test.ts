import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import LibrariesSettings from './LibrariesSettings.vue'

describe('LibrariesSettings', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    setActivePinia(createPinia())
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('stacks library and root folder rows cleanly on mobile and wraps long names and paths', async () => {
    const longLibName = 'UltraLongPhysicalLibraryNameWithoutSpacesForMobileLayoutVerification'
    const longPath = '/mnt/storage/pool0/media/movies/remux/2160p/dolby-vision/very-long-unbroken-folder-name'
    const longVlName = 'UltraLongVirtualLibraryNameWithoutSpacesForMobileLayoutVerification'

    fetchMock.mockImplementation(async (url: string) => {
      if (url.endsWith('/api/v1/libraries')) {
        return new Response(
          JSON.stringify([
            {
              id: 'lib-1',
              name: longLibName,
              media_type: 'movies',
              default_tier: '4k',
              default_quality_profile_id: 'prof-1',
              default_quality_profile_name: 'UHD-Remux-DolbyVision-Profile',
              default_monitor_preset: 'all',
              default_minimum_availability: 'released',
              default_use_season_folders: true,
              monitor_on_scan: true,
              default_tags: ['ultra-long-default-tag-name'],
              enabled: true,
              item_count: 42,
              total_size_bytes: 1_500_000_000_000,
              root_folders: [
                {
                  id: 'rf-1',
                  path: longPath,
                  is_default: true,
                  health: {
                    exists: true,
                    readable: true,
                    writable: true,
                    free_bytes: 500_000_000_000,
                    total_bytes: 2_000_000_000_000,
                    device_id: 1,
                  },
                },
              ],
            },
          ]),
          { status: 200, headers: { 'content-type': 'application/json' } },
        )
      }
      if (url.endsWith('/api/v1/libraries/virtual')) {
        return new Response(
          JSON.stringify([
            {
              id: 'vl-1',
              name: longVlName,
              media_type: 'movies',
              rules: {
                resolution: '2160p',
                library_ids: ['lib-1'],
              },
              enabled: true,
            },
          ]),
          { status: 200, headers: { 'content-type': 'application/json' } },
        )
      }
      if (url.endsWith('/api/v1/settings/metadata')) {
        return new Response(JSON.stringify({ tmdb_configured: true }), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        })
      }
      if (url.endsWith('/api/v1/quality/profiles')) {
        return new Response(
          JSON.stringify([{ id: 'prof-1', name: 'UHD-Remux-DolbyVision-Profile', media_type: 'movies' }]),
          { status: 200, headers: { 'content-type': 'application/json' } },
        )
      }
      return new Response(JSON.stringify([]), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      })
    })

    const wrapper = mount(LibrariesSettings, {
      global: {
        stubs: {
          RouterLink: { template: '<a><slot /></a>' },
        },
      },
    })
    await flushPromises()

    const libTitle = wrapper.findAll('div').find((el) => el.text().trim() === longLibName)
    expect(libTitle?.classes()).toContain('wrap-anywhere')

    const pathSpan = wrapper.findAll('span').find((el) => el.text().trim() === longPath)
    expect(pathSpan?.classes()).toContain('break-all')
    expect(pathSpan?.classes()).toContain('flex-1')

    const vlTitle = wrapper.findAll('div').find((el) => el.text().trim() === longVlName)
    expect(vlTitle?.classes()).toContain('wrap-anywhere')

    const vlRulePill = wrapper.findAll('span').find((el) => el.text().trim() === `Library: ${longLibName}`)
    expect(vlRulePill?.classes()).toContain('max-w-full')
    expect(vlRulePill?.classes()).toContain('whitespace-normal')
    expect(vlRulePill?.classes()).toContain('wrap-anywhere')

    wrapper.unmount()
  })
})

import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useAuthStore } from '@/stores/auth'
import QueueView from './QueueView.vue'

describe('QueueView', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    setActivePinia(createPinia())
    const auth = useAuthStore()
    auth.user = {
      id: 'user-1',
      username: 'admin',
      email: null,
      roles: ['Admin'],
      permissions: ['queue.view', 'queue.manage', 'system.settings'],
      auth_method: 'session',
    }
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('stacks queue, history, and blocklist rows on mobile and wraps long unbroken strings safely', async () => {
    const longTitle =
      'Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.HDR.DV.TrueHD.7.1.Atmos-SuperLongReleaseGroupName'
    const longError =
      'Failed to import /downloads/complete/movies/Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX/file.mkv'

    fetchMock.mockImplementation(async (url: string) => {
      if (url.endsWith('/api/v1/downloads/queue')) {
        return new Response(
          JSON.stringify({
            clients: [
              {
                client_id: 'c1',
                client_name: 'qBittorrentPrimaryInstance',
                ok: true,
                items_count: 1,
                error: null,
              },
            ],
            items: [
              {
                client_id: 'c1',
                client_name: 'qBittorrentPrimaryInstance',
                client_type: 'qbittorrent',
                protocol: 'torrent',
                external_id: 'hash-1',
                title: longTitle,
                category: 'movies-uhd',
                status: 'downloading',
                size_bytes: 50_000_000_000,
                remaining_bytes: 25_000_000_000,
                progress_pct: 50,
                download_speed_bps: 10_000_000,
                eta_seconds: 2500,
                remote_output_path: '/downloads/dune',
                mapped_output_path: null,
                error_message: longError,
              },
            ],
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        )
      }
      if (url.endsWith('/api/v1/downloads/history?limit=150')) {
        return new Response(
          JSON.stringify([
            {
              id: 'hist-1',
              event_type: 'upgraded',
              media_item_id: 'media-1',
              media_title: 'Dune: Part Two',
              version_target_id: null,
              episode_id: null,
              tracked_download_id: null,
              source_title: longTitle,
              quality: 'Remux-2160p',
              custom_format_score: 1200,
              protocol: 'torrent',
              indexer_name: 'PrivateTracker',
              download_client_name: 'qBittorrentPrimaryInstance',
              details: { reason: 'NZBGet aborted: article health dropped to 82.4% (missing articles / DMCA)' },
              created_at: new Date().toISOString(),
            },
          ]),
          { status: 200, headers: { 'content-type': 'application/json' } },
        )
      }
      if (url.endsWith('/api/v1/downloads/blocklist')) {
        return new Response(
          JSON.stringify([
            {
              id: 'bl-1',
              protocol: 'torrent',
              release_title: longTitle,
              reason: 'Removed from queue by user',
              created_at: new Date().toISOString(),
            },
          ]),
          { status: 200, headers: { 'content-type': 'application/json' } },
        )
      }
      return new Response(JSON.stringify([]), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      })
    })

    const wrapper = mount(QueueView, {
      global: {
        stubs: {
          RouterLink: { template: '<a><slot /></a>' },
        },
      },
    })
    await flushPromises()

    // Active queue item title and error wrap cleanly without forcing horizontal overflow
    const titleEl = wrapper.findAll('div').find((el) => el.text().trim() === longTitle)
    expect(titleEl?.classes()).toContain('wrap-anywhere')

    const errSpan = wrapper.findAll('span').find((el) => el.text().trim() === longError)
    expect(errSpan?.classes()).toContain('min-w-0')
    expect(errSpan?.classes()).toContain('wrap-anywhere')

    // Switch to History tab
    const historyTab = wrapper.findAll('[role="tab"]').find((b) => b.text().includes('History'))
    expect(historyTab).toBeDefined()
    await historyTab!.trigger('click')
    await flushPromises()

    const histTitle = wrapper.findAll('div').find((el) => el.text().trim() === longTitle)
    expect(histTitle?.classes()).toContain('wrap-anywhere')
    expect(wrapper.text()).toContain(
      'NZBGet aborted: article health dropped to 82.4% (missing articles / DMCA)',
    )

    // Switch to Blocklist tab
    const blocklistTab = wrapper.findAll('[role="tab"]').find((b) => b.text().includes('Blocklist'))
    expect(blocklistTab).toBeDefined()
    await blocklistTab!.trigger('click')
    await flushPromises()

    const blTitle = wrapper.findAll('div').find((el) => el.text().trim() === longTitle)
    expect(blTitle?.classes()).toContain('wrap-anywhere')

    wrapper.unmount()
  })

  it('keeps unpacking and still-importing NZBs in Active and moves imported items to Completed', async () => {
    fetchMock.mockImplementation(async (url: string) => {
      if (url.endsWith('/api/v1/downloads/queue')) {
        return new Response(
          JSON.stringify({
            clients: [
              { client_id: 'sab-1', client_name: 'SABnzbd', ok: true, items_count: 3, error: null },
            ],
            items: [
              {
                client_id: 'sab-1',
                client_name: 'SABnzbd',
                client_type: 'sabnzbd',
                protocol: 'usenet',
                external_id: 'nzo-unpack',
                title: 'Matrix.Resurrections.1080p.WEB-DL',
                category: 'movies',
                status: 'unpacking',
                status_detail: 'Unpacking: 2.1/4.8 GB',
                size_bytes: 5_000_000_000,
                remaining_bytes: 0,
                progress_pct: 44,
                download_speed_bps: 0,
                eta_seconds: null,
                remote_output_path: null,
                mapped_output_path: null,
                error_message: null,
              },
              {
                client_id: 'sab-1',
                client_name: 'SABnzbd',
                client_type: 'sabnzbd',
                protocol: 'usenet',
                external_id: 'nzo-importing',
                title: 'Evan.Almighty.1080p.BluRay',
                category: 'movies',
                status: 'completed',
                status_detail: null,
                size_bytes: 8_000_000_000,
                remaining_bytes: 0,
                progress_pct: 100,
                download_speed_bps: 0,
                eta_seconds: null,
                remote_output_path: '/data/complete/evan',
                mapped_output_path: '/data/complete/evan',
                error_message: null,
              },
              {
                client_id: 'sab-1',
                client_name: 'SABnzbd',
                client_type: 'sabnzbd',
                protocol: 'usenet',
                external_id: 'nzo-done',
                title: 'Bruce.Almighty.1080p.BluRay',
                category: 'movies',
                status: 'completed',
                status_detail: null,
                size_bytes: 8_000_000_000,
                remaining_bytes: 0,
                progress_pct: 100,
                download_speed_bps: 0,
                eta_seconds: null,
                remote_output_path: '/data/complete/bruce',
                mapped_output_path: '/data/complete/bruce',
                error_message: null,
              },
            ],
          }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        )
      }
      if (url.endsWith('/api/v1/downloads/tracked')) {
        return new Response(
          JSON.stringify([
            {
              id: 'td-importing',
              client_id: 'sab-1',
              client_name: 'SABnzbd',
              external_id: 'nzo-importing',
              protocol: 'usenet',
              category: 'movies',
              release_title: 'Evan.Almighty.1080p.BluRay',
              indexer_name: 'NzbPlanet',
              media_item_id: 'm-2',
              media_title: 'Evan Almighty',
              version_target_id: null,
              episode_ids: [],
              quality: 'Bluray-1080p',
              custom_format_score: 0,
              size_bytes: 8_000_000_000,
              state: 'importing',
              status_message: null,
              retry_count: 0,
              fallback_triggered: false,
              grabbed_at: new Date().toISOString(),
              imported_at: null,
              updated_at: new Date().toISOString(),
            },
            {
              id: 'td-done',
              client_id: 'sab-1',
              client_name: 'SABnzbd',
              external_id: 'nzo-done',
              protocol: 'usenet',
              category: 'movies',
              release_title: 'Bruce.Almighty.1080p.BluRay',
              indexer_name: 'NzbPlanet',
              media_item_id: 'm-1',
              media_title: 'Bruce Almighty',
              version_target_id: null,
              episode_ids: [],
              quality: 'Bluray-1080p',
              custom_format_score: 0,
              size_bytes: 8_000_000_000,
              state: 'imported',
              status_message: null,
              retry_count: 0,
              fallback_triggered: false,
              grabbed_at: new Date().toISOString(),
              imported_at: new Date().toISOString(),
              updated_at: new Date().toISOString(),
            },
          ]),
          { status: 200, headers: { 'content-type': 'application/json' } },
        )
      }
      return new Response(JSON.stringify([]), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      })
    })

    const wrapper = mount(QueueView, {
      global: {
        stubs: {
          RouterLink: { template: '<a><slot /></a>' },
        },
      },
    })
    await flushPromises()

    // Active tab shows unpacking NZB (with status_detail) AND completed-in-client NZB still importing in Marquee
    expect(wrapper.text()).toContain('Matrix.Resurrections.1080p.WEB-DL')
    expect(wrapper.text()).toContain('Unpacking: 2.1/4.8 GB')
    expect(wrapper.text()).toContain('Evan.Almighty.1080p.BluRay')
    expect(wrapper.text()).not.toContain('Bruce.Almighty.1080p.BluRay')

    // Completed tab shows only the imported item
    const completedTab = wrapper.findAll('[role="tab"]').find((b) => b.text().includes('Completed'))
    expect(completedTab).toBeDefined()
    await completedTab!.trigger('click')
    await flushPromises()

    expect(wrapper.text()).toContain('Bruce.Almighty.1080p.BluRay')
    expect(wrapper.text()).not.toContain('Matrix.Resurrections.1080p.WEB-DL')
    expect(wrapper.text()).not.toContain('Evan.Almighty.1080p.BluRay')

    wrapper.unmount()
  })
})

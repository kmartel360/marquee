import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import GeneralSettings from './GeneralSettings.vue'

function mockGeneralPayload(overrides: Record<string, unknown> = {}) {
  return {
    public_url: 'https://marquee.example.com/marquee',
    base_path: '/marquee',
    mounted_base_path: '',
    trusted_proxies: ['127.0.0.1/32', '172.16.0.0/12'],
    frame_ancestors: "'none'",
    config_dir: '/config',
    database_engine: 'sqlite',
    secret_key_source: 'file',
    postgres_key_warning: false,
    loaded_ca_certs: ['homelab-ca.crt'],
    observed_peer_ip: '192.168.1.50',
    effective_client_ip: '192.168.1.50',
    effective_origin: 'https://marquee.example.com',
    is_https: true,
    matched_trusted_proxy: false,
    observed_headers: {
      host: 'marquee.example.com',
      x_forwarded_for: '203.0.113.10',
      x_forwarded_proto: 'https',
      x_forwarded_host: 'marquee.example.com',
      cf_connecting_ip: null,
    },
    outbound_proxy_configured: false,
    ...overrides,
  }
}

describe('GeneralSettings', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('shows persistent subpath restart warning, supports Trust IP + Discard, and renders diagnostics tab', async () => {
    fetchMock
      .mockResolvedValueOnce(
        new Response(JSON.stringify(mockGeneralPayload()), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        }),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            detected_forward_auth_headers: {},
            oidc_callback_url: 'https://marquee.example.com/marquee/api/v1/auth/oidc/callback',
            plex_callback_url: 'https://marquee.example.com/marquee/login',
            suggestions: [],
          }),
          {
            status: 200,
            headers: { 'content-type': 'application/json' },
          },
        ),
      )

    const wrapper = mount(GeneralSettings)
    await flushPromises()

    // Persistent restart warning because base_path ('/marquee') !== mounted_base_path ('')
    expect(wrapper.text()).toContain('Restart required to mount new URL subpath')

    // Click Trust IP -> marks form dirty and appends 192.168.1.50/32
    const trustBtn = wrapper.findAll('button').find((b) => b.text().includes('Trust IP'))
    expect(trustBtn).toBeDefined()
    await trustBtn!.trigger('click')
    expect(wrapper.text()).toContain('Unsaved changes')

    // Discard restores clean state
    const discardBtn = wrapper.findAll('button').find((b) => b.text().includes('Discard'))
    expect(discardBtn).toBeDefined()
    await discardBtn!.trigger('click')
    expect(wrapper.text()).not.toContain('Unsaved changes')

    // Switch to Proxy Diagnostics tab
    const diagTab = wrapper.findAll('[role="tab"]').find((b) => b.text().includes('Diagnostics'))
    expect(diagTab).toBeDefined()
    await diagTab!.trigger('click')
    expect(wrapper.text()).toContain('Live Connection & Proxy Diagnostics')
    expect(wrapper.text()).toContain('203.0.113.10')
    expect(wrapper.text()).toContain('https://marquee.example.com/marquee/api/v1/auth/oidc/callback')
    expect(wrapper.text()).toContain('HTTPS (Secure Cookies)')
  })
})

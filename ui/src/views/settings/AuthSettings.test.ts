import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import AuthSettings from './AuthSettings.vue'

function mockAuthPayload(overrides: Record<string, unknown> = {}) {
  return {
    local_login_enabled: true,
    trusted_proxies_configured: false,
    oidc: {
      enabled: false,
      issuer_url: '',
      client_id: '',
      scopes: 'openid profile email',
      button_label: 'Sign in with SSO',
      group_claim: 'groups',
      group_role_map: {},
      default_role: 'User',
      auto_provision: true,
      allow_insecure_tls: false,
      has_client_secret: false,
    },
    plex: {
      enabled: true,
      client_identifier: 'marquee-test',
      server_machine_id: null,
      allow_shared_users: true,
      default_role: 'User',
      auto_provision: true,
      api_base_url: 'https://plex.tv',
    },
    jellyfin: {
      enabled: false,
      server_type: 'jellyfin',
      server_url: '',
      default_role: 'User',
      auto_provision: true,
      allow_insecure_tls: false,
    },
    forward_auth: {
      enabled: false,
      preset: 'authelia',
      user_header: 'Remote-User',
      email_header: 'Remote-Email',
      groups_header: 'Remote-Groups',
      group_delimiter: ',',
      group_role_map: {},
      default_role: 'User',
      auto_provision: true,
      cf_team_domain: '',
      cf_audience_tag: '',
      cf_verify_jwt: true,
    },
    ...overrides,
  }
}

describe('AuthSettings', () => {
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

  it('hides options for disabled providers and expands them when checked', async () => {
    fetchMock.mockResolvedValueOnce(
      new Response(JSON.stringify(mockAuthPayload()), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
    )

    const wrapper = mount(AuthSettings)
    await flushPromises()

    // OIDC is disabled -> its form fields should be hidden
    expect(wrapper.text()).not.toContain('Issuer URL')
    expect(wrapper.text()).not.toContain('Server URL')

    // Plex is enabled -> its form fields should be visible
    expect(wrapper.text()).toContain('PMS Machine Identifier')

    // Checking OIDC expands its form fields
    const oidcCheckbox = wrapper.find('input[aria-label="Enable OIDC login"]')
    await oidcCheckbox.setValue(true)
    expect(wrapper.text()).toContain('Issuer URL')
    expect(wrapper.text()).toContain('Save OIDC')

    // Unchecking previously-saved Plex shows the disable confirmation bar
    const plexCheckbox = wrapper.find('input[aria-label="Enable Plex login"]')
    await plexCheckbox.setValue(false)
    expect(wrapper.text()).not.toContain('PMS Machine Identifier')
    expect(wrapper.text()).toContain('Disable Plex')
  })
})

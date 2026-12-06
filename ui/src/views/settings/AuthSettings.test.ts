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
      has_client_secret: true,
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

function mockInitialResponses(overrides: Record<string, unknown> = {}) {
  return [
    new Response(JSON.stringify(mockAuthPayload(overrides)), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    }),
    new Response(JSON.stringify({ roles: [{ name: 'Admin' }, { name: 'User' }] }), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    }),
  ]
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

  it('switches provider tabs, hides disabled forms, and requires confirmation to disable', async () => {
    const [authRes, rolesRes] = mockInitialResponses()
    fetchMock.mockResolvedValueOnce(authRes).mockResolvedValueOnce(rolesRes)

    const wrapper = mount(AuthSettings)
    await flushPromises()

    // Default tab is Local & General
    expect(wrapper.text()).toContain('Local Password Login')
    expect(wrapper.text()).toContain('External Sign-In Providers')

    // Switch to OIDC tab -> disabled initially, form fields hidden
    const oidcTab = wrapper.findAll('[role="tab"]').find((b) => b.text().includes('OIDC'))
    expect(oidcTab).toBeDefined()
    await oidcTab!.trigger('click')
    expect(wrapper.text()).not.toContain('Issuer URL')

    // Checking OIDC expands its form fields and shows the Callback URI helper
    const oidcCheckbox = wrapper.find('input[aria-label="Enable OIDC login"]')
    await oidcCheckbox.setValue(true)
    expect(wrapper.text()).toContain('Issuer URL')
    expect(wrapper.text()).toContain('/api/v1/auth/oidc/callback')
    expect(wrapper.text()).toContain('Save OIDC')

    // Clear / Undo secret toggles cleanly
    const clearBtn = wrapper.findAll('button').find((b) => b.text() === 'Clear')
    expect(clearBtn).toBeDefined()
    await clearBtn!.trigger('click')
    expect(wrapper.text()).toContain('Will clear on save')
    const undoBtn = wrapper.findAll('button').find((b) => b.text().includes('Undo'))
    expect(undoBtn).toBeDefined()
    await undoBtn!.trigger('click')
    expect(wrapper.text()).toContain('Saved (Encrypted)')

    // Switch to Plex tab -> enabled with null machine ID disables Save Plex
    const plexTab = wrapper.findAll('[role="tab"]').find((b) => b.text().includes('Plex'))
    await plexTab!.trigger('click')
    expect(wrapper.text()).toContain('PMS Machine Identifier')
    const savePlexBtn = wrapper.findAll('button').find((b) => b.text().includes('Save Plex'))
    expect(savePlexBtn?.attributes('disabled')).toBeDefined()

    // Unchecking previously-saved Plex shows the disable confirmation bar
    const plexCheckbox = wrapper.find('input[aria-label="Enable Plex login"]')
    await plexCheckbox.setValue(false)
    expect(wrapper.text()).not.toContain('PMS Machine Identifier')
    expect(wrapper.text()).toContain('Disable Plex')
  })

  it('requires explicit confirmation before disabling local password login', async () => {
    const [authRes, rolesRes] = mockInitialResponses()
    fetchMock.mockResolvedValueOnce(authRes).mockResolvedValueOnce(rolesRes)

    const wrapper = mount(AuthSettings)
    await flushPromises()

    const localCheckbox = wrapper.find('input[aria-label="Enable local password login"]')
    await localCheckbox.setValue(false)

    // No PUT fired yet — confirmation bar appears first
    expect(fetchMock).toHaveBeenCalledTimes(2)
    expect(wrapper.text()).toContain('Confirm disabling local password login?')
    expect(wrapper.text()).toContain('Disable Local Login')
  })
})

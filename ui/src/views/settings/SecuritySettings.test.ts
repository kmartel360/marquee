import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import SecuritySettings from './SecuritySettings.vue'

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/settings/security', name: 'security', component: SecuritySettings },
      { path: '/login', name: 'login', component: { template: '<div />' } },
    ],
  })
}

function mockSecurityResponses() {
  const sessions = [
    {
      id: 's-1',
      ip_address: '192.168.1.10',
      user_agent: 'Mozilla/5.0',
      created_at: '2026-01-01T12:00:00Z',
      expires_at: '2026-02-01T12:00:00Z',
      is_current: true,
    },
  ]
  const apiKeys = [
    {
      id: 'k-1',
      name: 'Bazarr',
      key_prefix: 'mq_123456789',
      scopes: ['library.view'],
      last_used_at: null,
      created_at: '2026-01-01T12:00:00Z',
    },
  ]
  const auditLogs = [
    {
      id: 'a-1',
      user_id: 'u-1',
      username: 'kevin',
      event_type: 'auth.login.success',
      provider: 'local',
      ip_address: '192.168.1.10',
      user_agent: 'Mozilla/5.0',
      details: null,
      created_at: '2026-01-01T12:00:00Z',
    },
    {
      id: 'a-2',
      user_id: null,
      username: null,
      event_type: 'auth.login.failed',
      provider: 'local',
      ip_address: '203.0.113.55',
      user_agent: 'curl/8.0',
      details: { reason: 'invalid_password' },
      created_at: '2026-01-01T12:05:00Z',
    },
  ]

  return [
    new Response(JSON.stringify(sessions), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    }),
    new Response(JSON.stringify(apiKeys), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    }),
    new Response(JSON.stringify(auditLogs), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    }),
  ]
}

describe('SecuritySettings', () => {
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

  it('requires confirmations for key deletion and logout all, and renders resolved usernames in Audit Log', async () => {
    const [sessRes, keyRes, auditRes] = mockSecurityResponses()
    fetchMock
      .mockResolvedValueOnce(sessRes)
      .mockResolvedValueOnce(keyRes)
      .mockResolvedValueOnce(auditRes)

    const router = makeRouter()
    await router.push('/settings/security')
    await router.isReady()

    const wrapper = mount(SecuritySettings, {
      global: { plugins: [router] },
    })
    await flushPromises()

    // Default tab is API Keys
    expect(wrapper.text()).toContain('Bazarr')
    const deleteKeyBtn = wrapper.find('button[aria-label="Delete API key Bazarr"]')
    await deleteKeyBtn.trigger('click')
    expect(fetchMock).toHaveBeenCalledTimes(3)
    expect(wrapper.text()).toContain('Revoke key?')

    // Switch to Active Sessions tab -> Log Out All Devices requires confirmation
    const sessionsTab = wrapper.findAll('[role="tab"]').find((b) => b.text().includes('Active Sessions'))
    await sessionsTab!.trigger('click')
    const logoutAllBtn = wrapper.findAll('button').find((b) => b.text().includes('Log Out All Devices'))
    await logoutAllBtn!.trigger('click')
    expect(fetchMock).toHaveBeenCalledTimes(3)
    expect(wrapper.text()).toContain('Confirm Log Out All')

    // Switch to Audit Log tab -> shows resolved username 'kevin' and search filters results
    const auditTab = wrapper.findAll('[role="tab"]').find((b) => b.text().includes('Audit Log'))
    await auditTab!.trigger('click')
    expect(wrapper.text()).toContain('kevin')
    expect(wrapper.text()).toContain('auth.login.failed')

    const searchInput = wrapper.find('input[placeholder*="Filter events"]')
    await searchInput.setValue('203.0.113.55')
    expect(wrapper.text()).toContain('auth.login.failed')
    expect(wrapper.text()).not.toContain('auth.login.success')
  })
})

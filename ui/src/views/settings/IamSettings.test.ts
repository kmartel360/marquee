import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import IamSettings from './IamSettings.vue'

function mockIamResponses() {
  const users = [
    {
      id: 'u-1',
      username: 'admin',
      email: 'admin@example.com',
      disabled: false,
      roles: ['Admin'],
      policy_overrides: null,
      created_at: '2026-01-01T00:00:00Z',
    },
    {
      id: 'u-2',
      username: 'alice',
      email: 'alice@example.com',
      disabled: false,
      roles: ['User'],
      policy_overrides: null,
      created_at: '2026-01-02T00:00:00Z',
    },
  ]

  const roles = {
    roles: [
      {
        id: 'r-admin',
        name: 'Admin',
        description: 'Full administrative access.',
        is_system: true,
        is_builtin: true,
        permissions: ['*'],
      },
      {
        id: 'r-user',
        name: 'User',
        description: 'Standard user able to browse, add, and manage library items.',
        is_system: false,
        is_builtin: true,
        permissions: ['library.view', 'library.manage', 'queue.view', 'calendar.view'],
      },
    ],
    all_permissions: [
      'library.view',
      'library.manage',
      'library.delete',
      'calendar.view',
      'queue.view',
      'queue.manage',
      'system.settings',
      'system.users',
      'system.audit',
    ],
  }

  return [
    new Response(JSON.stringify(users), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    }),
    new Response(JSON.stringify(roles), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    }),
  ]
}

describe('IamSettings', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('requires delete confirmation, supports Manage modal password reset, and renders grouped permissions on Roles tab', async () => {
    const [usersRes, rolesRes] = mockIamResponses()
    fetchMock.mockResolvedValueOnce(usersRes).mockResolvedValueOnce(rolesRes)

    const wrapper = mount(IamSettings)
    await flushPromises()

    // Users tab is active by default
    expect(wrapper.text()).toContain('alice')

    // Clicking trash icon shows confirmation without firing DELETE yet
    const deleteAliceBtn = wrapper.find('button[aria-label="Delete user alice"]')
    await deleteAliceBtn.trigger('click')
    expect(fetchMock).toHaveBeenCalledTimes(2)
    expect(wrapper.text()).toContain('Delete alice?')

    // Cancel delete confirmation, then open Manage modal for alice
    const cancelDeleteBtn = wrapper.findAll('button').find((b) => b.text() === 'Cancel')
    await cancelDeleteBtn!.trigger('click')
    const manageButtons = wrapper.findAll('button').filter((b) => b.text().includes('Manage'))
    await manageButtons[1].trigger('click')
    expect(wrapper.text()).toContain('Manage User — alice')
    expect(wrapper.text()).toContain('Reset Local Password')
    expect(wrapper.text()).toContain('Library & Calendar')
    expect(wrapper.text()).toContain('Downloads & Queue')
    expect(wrapper.text()).toContain('System & Security')

    // Close modal and switch to Roles & Permissions tab
    const closeBtn = wrapper.find('button[aria-label="Close modal"]')
    await closeBtn.trigger('click')
    const rolesTab = wrapper.findAll('[role="tab"]').find((b) => b.text().includes('Roles'))
    await rolesTab!.trigger('click')
    expect(wrapper.text()).toContain('Roles & Presets')
    expect(wrapper.text()).toContain('Browse Library')
    expect(wrapper.text()).toContain('Manage Library')
  })
})

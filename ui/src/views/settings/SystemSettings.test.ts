import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import { useAuthStore } from '@/stores/auth'
import SystemSettings from './SystemSettings.vue'

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/settings/system', component: SystemSettings },
      { path: '/setup', component: { template: '<div />' } },
    ],
  })
}

function mockSystemResponses() {
  const tasks = [
    {
      id: 'rss_sync',
      name: 'RSS Sync',
      description: 'Polls enabled indexers for new releases.',
      interval_secs: 900,
      status: 'idle',
      last_run_at: null,
      next_run_at: '2026-01-01T12:15:00Z',
      last_message: 'Checked 2 indexers',
    },
  ]
  const backups = [
    {
      filename: 'marquee-backup-20260101.json',
      size_bytes: 2048,
      created_at: '2026-01-01T12:00:00Z',
    },
  ]
  const status = {
    app: 'marquee',
    version: '0.5.0',
    api_version: 'v1',
    database_engine: 'sqlite',
    read_only: false,
    started_at: '2026-01-01T10:00:00Z',
    uptime_seconds: 7200,
    base_path: '',
    openapi_url: '/api/v1/openapi.json',
  }
  const health = {
    issues: [],
    error_count: 0,
    warning_count: 0,
  }
  const diskspace = [
    {
      root_folder_id: 'rf1',
      library_id: 'lib1',
      library_name: 'Movies',
      path: '/media/movies',
      label: 'Movies',
      exists: true,
      writable: true,
      free_bytes: 500 * 1024 * 1024 * 1024,
      total_bytes: 1000 * 1024 * 1024 * 1024,
    },
  ]
  const general = {
    config_dir: '/config',
    database_engine: 'sqlite',
    secret_key_source: 'file',
    postgres_key_warning: false,
    loaded_ca_certs: ['homelab-ca.crt'],
    outbound_proxy_configured: false,
  }
  const automation = {
    cdh_enabled: true,
    cdh_interval_secs: 60,
    auto_fallback_on_failure: true,
    max_import_retries: 3,
    rss_enabled: true,
    rss_interval_secs: 900,
    sweep_enabled: false,
    upgrade_sweep_enabled: false,
    sweep_interval_secs: 3600,
    sweep_batch_size: 10,
    sweep_cooldown_hours: 24,
    max_active_downloads: 10,
    max_auto_grabs_per_hour: 20,
    default_seed_ratio_limit: null,
    default_seed_time_limit_mins: null,
    warn_on_copy_fallback: true,
  }
  const logLevel = { level: 'info' }
  const logs = {
    lines: ['2026-01-01 INFO server started', '2026-01-01 WARN slow indexer response'],
  }

  return [tasks, backups, status, health, diskspace, general, automation, logLevel, logs].map(
    (payload) =>
      new Response(JSON.stringify(payload), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
  )
}

describe('SystemSettings', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('switches tabs, formats task intervals & backup sizes, requires delete confirmation, and filters logs', async () => {
    for (const res of mockSystemResponses()) {
      fetchMock.mockResolvedValueOnce(res)
    }

    const pinia = createPinia()
    setActivePinia(pinia)
    const auth = useAuthStore()
    auth.user = {
      id: 'u1',
      username: 'admin',
      email: null,
      auth_method: 'session',
      roles: ['Admin'],
      permissions: ['system.settings', 'system.users', 'system.audit'],
    }

    const router = makeRouter()
    await router.push('/settings/system')
    await router.isReady()

    const wrapper = mount(SystemSettings, {
      global: { plugins: [pinia, router] },
    })
    await flushPromises()

    // Tasks & Automation tab is active by default
    expect(wrapper.text()).toContain('RSS Sync')
    expect(wrapper.text()).toContain('every 15m')

    // Switch to Backups & Setup tab
    const backupsTab = wrapper.findAll('[role="tab"]').find((b) => b.text().includes('Backups'))
    await backupsTab!.trigger('click')
    expect(wrapper.text()).toContain('marquee-backup-20260101.json')
    expect(wrapper.text()).toContain('2.0 KB')

    const delBtn = wrapper.find('button[aria-label="Delete backup marquee-backup-20260101.json"]')
    await delBtn.trigger('click')
    expect(fetchMock).toHaveBeenCalledTimes(9)
    expect(wrapper.text()).toContain('Delete?')

    // Switch to Logs tab and filter lines
    const logsTab = wrapper.findAll('[role="tab"]').find((b) => b.text().includes('Logs'))
    await logsTab!.trigger('click')
    const filterInput = wrapper.find('input[placeholder*="Filter log lines"]')
    await filterInput.setValue('slow indexer')
    expect(wrapper.text()).toContain('slow indexer response')
    expect(wrapper.text()).not.toContain('server started')

    // Switch to Health & Status tab
    const diagTab = wrapper.findAll('[role="tab"]').find((b) => b.text().includes('Health'))
    await diagTab!.trigger('click')
    expect(wrapper.text()).toContain('System Health & Status')
    expect(wrapper.text()).toContain('v0.5.0')
    expect(wrapper.text()).toContain('All checks passing')
    expect(wrapper.text()).toContain('homelab-ca.crt')
    expect(wrapper.text()).toContain('/media/movies')
  })
})

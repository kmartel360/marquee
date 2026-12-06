import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import AppShell from '@/components/AppShell.vue'
import SettingsLayout from './SettingsLayout.vue'

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      {
        path: '/',
        component: AppShell,
        children: [
          { path: '', name: 'home', component: { template: '<div />' } },
          { path: 'search', name: 'search', component: { template: '<div />' } },
          {
            path: 'settings',
            component: SettingsLayout,
            children: [
              { path: 'general', component: { template: '<div>General Content</div>' } },
              { path: 'libraries', component: { template: '<div>Libraries Content</div>' } },
              { path: 'media-management', component: { template: '<div />' } },
              { path: 'quality', component: { template: '<div />' } },
              { path: 'indexers', component: { template: '<div />' } },
              { path: 'downloads', component: { template: '<div />' } },
              { path: 'media-servers', component: { template: '<div />' } },
              { path: 'integrations', component: { template: '<div />' } },
              { path: 'metadata', component: { template: '<div />' } },
              { path: 'notifications', component: { template: '<div />' } },
              { path: 'auth', component: { template: '<div>Auth Content</div>' } },
              { path: 'iam', component: { template: '<div />' } },
              { path: 'security', component: { template: '<div />' } },
              { path: 'system', component: { template: '<div />' } },
            ],
          },
        ],
      },
    ],
  })
}

describe('SettingsLayout', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    setActivePinia(createPinia())
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
    fetchMock.mockResolvedValue(
      new Response(JSON.stringify([]), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
    )
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('renders two-level grouped sidebar, breadcrumb header, and filters by keyword', async () => {
    const router = makeRouter()
    await router.push('/settings/auth')
    await router.isReady()

    const wrapper = mount(AppShell, {
      global: { plugins: [router] },
    })
    await flushPromises()

    expect(wrapper.text()).toContain('Back to Marquee')
    expect(wrapper.text()).toContain('Media & Libraries')
    expect(wrapper.text()).toContain('Acquisition')
    expect(wrapper.text()).toContain('Integrations')
    expect(wrapper.text()).toContain('Access & Identity')
    expect(wrapper.text()).toContain('System')
    expect(wrapper.text()).toContain('Settings / Access & Identity')
    expect(wrapper.text()).toContain('Auth Content')

    // Keyword filter: "plex" should match Authentication and Media Servers
    const filterInput = wrapper.find('input[aria-label="Filter settings"]')
    await filterInput.setValue('plex')

    const navText = wrapper.find('aside nav').text()
    expect(navText).toContain('Authentication')
    expect(navText).toContain('Media Servers')
    expect(navText).not.toContain('Indexers')
    expect(navText).not.toContain('Quality & Formats')

    // Keyword filter: "prowlarr" should match Prowlarr & External Apps under Integrations
    await filterInput.setValue('prowlarr')
    const prowlarrNav = wrapper.find('aside nav').text()
    expect(prowlarrNav).toContain('Integrations')
    expect(prowlarrNav).toContain('Prowlarr & External Apps')
    expect(prowlarrNav).not.toContain('Indexers')

    // Keyword filter: "tmdb" should match Metadata Providers under Integrations
    await filterInput.setValue('tmdb')
    const tmdbNav = wrapper.find('aside nav').text()
    expect(tmdbNav).toContain('Metadata Providers')
    expect(tmdbNav).not.toContain('Libraries & Folders')
  })
})

import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import AppShell from './AppShell.vue'

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      {
        path: '/',
        component: AppShell,
        children: [
          { path: '', name: 'home', component: { template: '<div>Dashboard Page</div>' }, meta: { title: 'Dashboard' } },
          { path: 'queue', name: 'queue', component: { template: '<div>Queue Page</div>' }, meta: { title: 'Downloads & Queue' } },
          { path: 'library/:libraryId', name: 'library', component: { template: '<div>Library Page</div>' }, meta: { title: 'Library' } },
          { path: 'search', name: 'search', component: { template: '<div>Search Page</div>' }, meta: { title: 'Search' } },
          { path: 'settings/general', name: 'settings-general', component: { template: '<div>Settings General</div>' }, meta: { title: 'Settings · General' } },
        ],
      },
    ],
  })
}

describe('AppShell', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    setActivePinia(createPinia())
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
    try {
      localStorage.removeItem('marquee.sidebar.collapsed.v1')
    } catch {
      // ignore
    }
    fetchMock.mockImplementation(async (url: string) => {
      if (url.endsWith('/api/v1/libraries')) {
        return new Response(
          JSON.stringify([
            { id: 'lib-1', name: 'Movies', media_type: 'movies' },
            { id: 'lib-2', name: 'TV Shows', media_type: 'tv' },
          ]),
          { status: 200, headers: { 'content-type': 'application/json' } },
        )
      }
      if (url.endsWith('/api/v1/downloads/queue')) {
        return new Response(JSON.stringify({ items: [] }), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        })
      }
      return new Response(JSON.stringify([]), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      })
    })
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('keeps the sidebar mounted without re-fetching libraries across nav transitions', async () => {
    const router = makeRouter()
    await router.push('/')
    await router.isReady()

    const wrapper = mount(
      { template: '<RouterView />' },
      { global: { plugins: [router] } },
    )
    await flushPromises()

    expect(wrapper.text()).toContain('Dashboard Page')
    expect(wrapper.text()).toContain('Movies')
    expect(wrapper.text()).toContain('TV Shows')

    const initialLibFetches = fetchMock.mock.calls.filter(([u]) =>
      String(u).endsWith('/api/v1/libraries'),
    ).length
    expect(initialLibFetches).toBe(1)

    // Navigate between routes — AppShell stays mounted and does NOT re-fetch libraries
    await router.push('/library/lib-2')
    await flushPromises()
    expect(wrapper.text()).toContain('Library Page')

    await router.push('/queue')
    await flushPromises()
    expect(wrapper.text()).toContain('Queue Page')

    const afterNavLibFetches = fetchMock.mock.calls.filter(([u]) =>
      String(u).endsWith('/api/v1/libraries'),
    ).length
    expect(afterNavLibFetches).toBe(1)
  })

  it('toggles between expanded sidebar (w-60) and collapsed icon rail (w-16)', async () => {
    const router = makeRouter()
    await router.push('/')
    await router.isReady()

    const wrapper = mount(AppShell, {
      global: { plugins: [router] },
    })
    await flushPromises()

    const aside = wrapper.find('aside')
    expect(aside.classes()).toContain('md:w-60')

    const toggleBtn = wrapper.find('button[aria-label="Collapse sidebar"]')
    expect(toggleBtn.exists()).toBe(true)
    await toggleBtn.trigger('click')

    expect(aside.classes()).toContain('md:w-16')
    expect(wrapper.find('button[aria-label="Expand sidebar"]').exists()).toBe(true)

    // Expand back
    await wrapper.find('button[aria-label="Expand sidebar"]').trigger('click')
    expect(aside.classes()).toContain('md:w-60')
  })
})

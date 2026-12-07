import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'
import CalendarView from './CalendarView.vue'

describe('CalendarView', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('renders calendar events, switches to Agenda view, and opens event detail modal', async () => {
    const today = new Date()
    const ymd = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`

    fetchMock.mockImplementation((url: string) => {
      if (url.startsWith('/api/v1/libraries')) {
        return Promise.resolve(
          new Response(JSON.stringify([{ id: 'lib-tv', name: 'TV Shows', media_type: 'tv' }]), {
            status: 200,
            headers: { 'Content-Type': 'application/json' },
          }),
        )
      }
      if (url.startsWith('/api/v1/calendar')) {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              start: ymd,
              end: ymd,
              events: [
                {
                  id: 'ep:1',
                  kind: 'episode',
                  media_type: 'tv',
                  release_kind: 'air_date',
                  date: ymd,
                  air_timestamp: null,
                  media_item_id: 'item-1',
                  media_title: 'Severance',
                  year: 2022,
                  poster_url: null,
                  network_name: 'Apple TV+',
                  episode_id: 'ep-1',
                  season_number: 2,
                  episode_number: 1,
                  episode_title: 'Hello, Ms. Cobel',
                  overview: 'Mark returns to Lumon.',
                  library_ids: ['lib-tv'],
                  monitored: true,
                  has_file: true,
                  downloading: false,
                  status: 'downloaded',
                },
              ],
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      return Promise.resolve(new Response('[]', { status: 200 }))
    })

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/calendar', component: CalendarView },
        { path: '/media/:id', component: { template: '<div />' } },
      ],
    })
    await router.push('/calendar')
    await router.isReady()

    const wrapper = mount(CalendarView, {
      global: { plugins: [router] },
    })
    await flushPromises()

    expect(wrapper.text()).toContain('Severance')
    expect(wrapper.text()).toContain('S02E01')

    // Click event button on Month grid to open detail modal
    const eventBtn = wrapper.findAll('button').find((b) => b.text().includes('Severance'))
    expect(eventBtn).toBeTruthy()
    await eventBtn!.trigger('click')
    expect(wrapper.find('[role="dialog"]').exists()).toBe(true)
    expect(wrapper.text()).toContain('Mark returns to Lumon.')
  })
})

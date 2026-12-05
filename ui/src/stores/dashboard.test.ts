import { createPinia, setActivePinia } from 'pinia'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { DASHBOARD_STORAGE_KEY, useDashboardStore } from './dashboard'

function createMemoryStorage() {
  const map = new Map<string, string>()
  return {
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => {
      map.set(k, v)
    },
    removeItem: (k: string) => {
      map.delete(k)
    },
    clear: () => {
      map.clear()
    },
  }
}

describe('dashboard store', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.stubGlobal('localStorage', createMemoryStorage())
  })

  it('toggles widget visibility, changes width, and persists layout', () => {
    const store = useDashboardStore()
    store.init()

    const initialEnabled = store.enabledWidgets.map((w) => w.id)
    expect(initialEnabled).toContain('kpi')
    expect(initialEnabled).toContain('recent')

    store.toggleWidget('queue')
    expect(store.enabledWidgets.some((w) => w.id === 'queue')).toBe(false)

    store.setWidgetWidth('triage', 'full')
    expect(store.widgets.find((w) => w.id === 'triage')?.width).toBe('full')

    const saved = JSON.parse(localStorage.getItem(DASHBOARD_STORAGE_KEY) || '[]')
    expect(saved.find((w: { id: string }) => w.id === 'queue')?.enabled).toBe(false)
    expect(saved.find((w: { id: string }) => w.id === 'triage')?.width).toBe('full')
  })

  it('reorders widgets by drag id and resets cleanly to defaults', () => {
    const store = useDashboardStore()
    store.init()

    store.reorderById('storage', 'kpi')
    expect(store.widgets[0].id).toBe('storage')

    store.resetDefaults()
    expect(store.widgets[0].id).toBe('kpi')
    expect(store.enabledWidgets.some((w) => w.id === 'queue')).toBe(true)
  })
})

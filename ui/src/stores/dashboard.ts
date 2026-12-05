import { defineStore } from 'pinia'
import { computed, ref } from 'vue'

export type DashboardWidgetId =
  | 'kpi'
  | 'recent'
  | 'queue'
  | 'triage'
  | 'upcoming'
  | 'storage'
  | 'services'
  | 'activity'

export type WidgetWidth = 'full' | 'half'

export interface DashboardWidgetDef {
  id: DashboardWidgetId
  title: string
  description: string
  defaultEnabled: boolean
  defaultWidth: WidgetWidth
}

export interface DashboardWidgetConfig {
  id: DashboardWidgetId
  enabled: boolean
  width: WidgetWidth
}

export const DASHBOARD_STORAGE_KEY = 'marquee.dashboard.v1'

export const DASHBOARD_WIDGET_DEFS: DashboardWidgetDef[] = [
  {
    id: 'kpi',
    title: 'Library Summary',
    description: 'Compact KPI strip for Movies, TV Shows, Active Queue, Storage, and Health.',
    defaultEnabled: true,
    defaultWidth: 'full',
  },
  {
    id: 'recent',
    title: 'Recently Added',
    description: 'Horizontal poster shelf of newly added movies and TV shows.',
    defaultEnabled: true,
    defaultWidth: 'full',
  },
  {
    id: 'triage',
    title: 'Needs Attention',
    description: 'Actionable tabs for Missing titles, Upgrades (cutoff unmet), and Unmatched files.',
    defaultEnabled: true,
    defaultWidth: 'half',
  },
  {
    id: 'storage',
    title: 'Storage & Libraries',
    description: 'Per-library disk usage breakdown and file counts.',
    defaultEnabled: true,
    defaultWidth: 'half',
  },
  {
    id: 'queue',
    title: 'Active Downloads & Queue',
    description: 'Optional compact live download progress widget linking to the full Queue page.',
    defaultEnabled: true,
    defaultWidth: 'half',
  },
  {
    id: 'services',
    title: 'Services & Integrations',
    description: 'Live status for configured download clients and indexers.',
    defaultEnabled: true,
    defaultWidth: 'half',
  },
  {
    id: 'upcoming',
    title: 'Upcoming Releases',
    description: 'Monitored movies and series with upcoming release dates.',
    defaultEnabled: false,
    defaultWidth: 'half',
  },
  {
    id: 'activity',
    title: 'Background Tasks',
    description: 'Recent scheduled tasks and quick manual run controls.',
    defaultEnabled: false,
    defaultWidth: 'half',
  },
]

function buildDefaultLayout(): DashboardWidgetConfig[] {
  return DASHBOARD_WIDGET_DEFS.map((d) => ({
    id: d.id,
    enabled: d.defaultEnabled,
    width: d.defaultWidth,
  }))
}

export const useDashboardStore = defineStore('dashboard', () => {
  const widgets = ref<DashboardWidgetConfig[]>(buildDefaultLayout())
  const initialized = ref(false)

  const enabledWidgets = computed(() => widgets.value.filter((w) => w.enabled))

  function persist() {
    try {
      localStorage.setItem(DASHBOARD_STORAGE_KEY, JSON.stringify(widgets.value))
    } catch {
      // ignore storage errors
    }
  }

  function init() {
    if (initialized.value) return
    initialized.value = true

    try {
      const raw = localStorage.getItem(DASHBOARD_STORAGE_KEY)
      if (!raw) return
      const parsed = JSON.parse(raw)
      if (!Array.isArray(parsed)) return

      const validIds = new Set(DASHBOARD_WIDGET_DEFS.map((d) => d.id))
      const seen = new Set<DashboardWidgetId>()
      const merged: DashboardWidgetConfig[] = []

      for (const entry of parsed) {
        if (entry && validIds.has(entry.id) && !seen.has(entry.id)) {
          seen.add(entry.id)
          merged.push({
            id: entry.id,
            enabled: Boolean(entry.enabled),
            width: entry.width === 'full' || entry.width === 'half' ? entry.width : 'half',
          })
        }
      }

      // Append any newly added widgets not yet in saved layout
      for (const def of DASHBOARD_WIDGET_DEFS) {
        if (!seen.has(def.id)) {
          merged.push({
            id: def.id,
            enabled: def.defaultEnabled,
            width: def.defaultWidth,
          })
        }
      }

      widgets.value = merged
    } catch {
      // ignore malformed storage
    }
  }

  function toggleWidget(id: DashboardWidgetId) {
    const target = widgets.value.find((w) => w.id === id)
    if (!target) return
    target.enabled = !target.enabled
    persist()
  }

  function setWidgetWidth(id: DashboardWidgetId, width: WidgetWidth) {
    const target = widgets.value.find((w) => w.id === id)
    if (!target) return
    target.width = width
    persist()
  }

  function moveWidget(id: DashboardWidgetId, delta: -1 | 1) {
    const idx = widgets.value.findIndex((w) => w.id === id)
    if (idx === -1) return
    const nextIdx = idx + delta
    if (nextIdx < 0 || nextIdx >= widgets.value.length) return
    const list = [...widgets.value]
    const [item] = list.splice(idx, 1)
    list.splice(nextIdx, 0, item)
    widgets.value = list
    persist()
  }

  function reorderById(sourceId: DashboardWidgetId, targetId: DashboardWidgetId) {
    if (sourceId === targetId) return
    const fromIdx = widgets.value.findIndex((w) => w.id === sourceId)
    const toIdx = widgets.value.findIndex((w) => w.id === targetId)
    if (fromIdx === -1 || toIdx === -1) return
    const list = [...widgets.value]
    const [moved] = list.splice(fromIdx, 1)
    list.splice(toIdx, 0, moved)
    widgets.value = list
    persist()
  }

  function resetDefaults() {
    widgets.value = buildDefaultLayout()
    persist()
  }

  return {
    widgets,
    enabledWidgets,
    initialized,
    init,
    toggleWidget,
    setWidgetWidth,
    moveWidget,
    reorderById,
    resetDefaults,
  }
})

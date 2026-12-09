import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { apiFetch } from '@/lib/api'

export type DashboardWidgetId =
  | 'kpi'
  | 'discover'
  | 'recent'
  | 'overnight'
  | 'upcoming'
  | 'triage'
  | 'storage'
  | 'queue'
  | 'services'
  | 'activity'

export type WidgetWidth = 'full' | 'half'
export type DashboardPresetId = 'focused' | 'balanced' | 'discover' | 'complete'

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
    id: 'discover',
    title: 'Discover',
    description: 'For You (Plex), Digital / Streaming, In Theaters, 4K Blu-ray, and New TV poster rail.',
    defaultEnabled: false,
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
    id: 'overnight',
    title: 'Overnight Activity',
    description: 'Recent grabs, hardlink imports, upgrades, and download failures.',
    defaultEnabled: true,
    defaultWidth: 'half',
  },
  {
    id: 'upcoming',
    title: 'Upcoming Releases',
    description: 'Monitored movies and episodes releasing over the next 14 days.',
    defaultEnabled: true,
    defaultWidth: 'half',
  },
  {
    id: 'triage',
    title: 'Needs Attention',
    description: 'Actionable tabs for Missing titles, Upgrades (cutoff unmet), and Unmatched items.',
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
    description: 'Compact live download and unpacking progress linking to the full Queue page.',
    defaultEnabled: true,
    defaultWidth: 'half',
  },
  {
    id: 'services',
    title: 'Services & Health',
    description: 'Live status for download clients, indexers, media servers, and health alerts.',
    defaultEnabled: true,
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

const PRESET_LAYOUTS: Record<DashboardPresetId, DashboardWidgetConfig[]> = {
  focused: [
    { id: 'kpi', enabled: true, width: 'full' },
    { id: 'queue', enabled: true, width: 'half' },
    { id: 'triage', enabled: true, width: 'half' },
    { id: 'overnight', enabled: true, width: 'half' },
    { id: 'services', enabled: true, width: 'half' },
    { id: 'storage', enabled: true, width: 'full' },
    { id: 'upcoming', enabled: false, width: 'half' },
    { id: 'recent', enabled: false, width: 'full' },
    { id: 'discover', enabled: false, width: 'full' },
    { id: 'activity', enabled: false, width: 'half' },
  ],
  balanced: DASHBOARD_WIDGET_DEFS.map((d) => ({
    id: d.id,
    enabled: d.defaultEnabled,
    width: d.defaultWidth,
  })),
  discover: [
    { id: 'kpi', enabled: true, width: 'full' },
    { id: 'discover', enabled: true, width: 'full' },
    { id: 'recent', enabled: true, width: 'full' },
    { id: 'upcoming', enabled: true, width: 'half' },
    { id: 'overnight', enabled: true, width: 'half' },
    { id: 'triage', enabled: true, width: 'half' },
    { id: 'queue', enabled: true, width: 'half' },
    { id: 'storage', enabled: false, width: 'half' },
    { id: 'services', enabled: false, width: 'half' },
    { id: 'activity', enabled: false, width: 'half' },
  ],
  complete: DASHBOARD_WIDGET_DEFS.map((d) => ({
    id: d.id,
    enabled: true,
    width: d.defaultWidth,
  })),
}

function buildDefaultLayout(): DashboardWidgetConfig[] {
  return PRESET_LAYOUTS.balanced.map((w) => ({ ...w }))
}

function normalizeLayout(raw: unknown): DashboardWidgetConfig[] | null {
  if (!Array.isArray(raw)) return null
  const validIds = new Set(DASHBOARD_WIDGET_DEFS.map((d) => d.id))
  const seen = new Set<DashboardWidgetId>()
  const merged: DashboardWidgetConfig[] = []

  for (const entry of raw) {
    if (entry && typeof entry === 'object' && validIds.has((entry as DashboardWidgetConfig).id)) {
      const e = entry as DashboardWidgetConfig
      if (!seen.has(e.id)) {
        seen.add(e.id)
        merged.push({
          id: e.id,
          enabled: Boolean(e.enabled),
          width: e.width === 'full' || e.width === 'half' ? e.width : 'half',
        })
      }
    }
  }

  for (const def of DASHBOARD_WIDGET_DEFS) {
    if (!seen.has(def.id)) {
      merged.push({
        id: def.id,
        enabled: def.defaultEnabled,
        width: def.defaultWidth,
      })
    }
  }

  return merged
}

export const useDashboardStore = defineStore('dashboard', () => {
  const widgets = ref<DashboardWidgetConfig[]>(buildDefaultLayout())
  const initialized = ref(false)
  let syncTimer: ReturnType<typeof setTimeout> | null = null

  const enabledWidgets = computed(() => widgets.value.filter((w) => w.enabled))

  function persist(syncRemote = true) {
    const plain = widgets.value.map((w) => ({ id: w.id, enabled: w.enabled, width: w.width }))
    try {
      localStorage.setItem(DASHBOARD_STORAGE_KEY, JSON.stringify(plain))
    } catch {
      // ignore storage errors
    }
    if (syncRemote) {
      if (syncTimer) clearTimeout(syncTimer)
      syncTimer = setTimeout(() => {
        syncTimer = null
        void apiFetch('/api/v1/auth/preferences', {
          method: 'PATCH',
          body: JSON.stringify({ dashboard: plain }),
        }).catch(() => {
          // non-fatal when offline or unauthenticated
        })
      }, 450)
    }
  }

  function init(serverPref?: unknown) {
    if (initialized.value) return
    initialized.value = true

    const fromServer = normalizeLayout(serverPref)
    if (fromServer) {
      widgets.value = fromServer
      persist(false)
      return
    }

    try {
      const raw = localStorage.getItem(DASHBOARD_STORAGE_KEY)
      if (!raw) return
      const normalized = normalizeLayout(JSON.parse(raw))
      if (normalized) {
        widgets.value = normalized
      }
    } catch {
      // ignore malformed storage
    }
  }

  function hydrateFromPreferences(serverPref: unknown) {
    const normalized = normalizeLayout(serverPref)
    if (normalized) {
      widgets.value = normalized
      initialized.value = true
      persist(false)
    }
  }

  function applyPreset(preset: DashboardPresetId) {
    const template = PRESET_LAYOUTS[preset]
    if (!template) return
    widgets.value = template.map((w) => ({ ...w }))
    persist(true)
  }

  function toggleWidget(id: DashboardWidgetId) {
    const target = widgets.value.find((w) => w.id === id)
    if (!target) return
    target.enabled = !target.enabled
    persist(true)
  }

  function setWidgetWidth(id: DashboardWidgetId, width: WidgetWidth) {
    const target = widgets.value.find((w) => w.id === id)
    if (!target) return
    target.width = width
    persist(true)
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
    persist(true)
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
    persist(true)
  }

  function resetDefaults() {
    widgets.value = buildDefaultLayout()
    persist(true)
  }

  return {
    widgets,
    enabledWidgets,
    initialized,
    init,
    hydrateFromPreferences,
    applyPreset,
    toggleWidget,
    setWidgetWidth,
    moveWidget,
    reorderById,
    resetDefaults,
  }
})

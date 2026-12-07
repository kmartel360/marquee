<script setup lang="ts">
import {
  ArrowDown,
  ArrowUp,
  CircleCheck,
  ChevronLeft,
  ChevronRight,
  Circle,
  Columns2,
  Download,
  Film,
  GripVertical,
  HardDrive,
  Play,
  RefreshCw,
  RotateCcw,
  SlidersHorizontal,
  Sparkles,
  Square,
  Tv,
  X,
} from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch, type ComponentPublicInstance } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { ApiError, apiFetch, getBasePath } from '@/lib/api'
import {
  formatBytes,
  formatRelativeDate,
  getCutoffUnmetVersions,
  getItemHdr,
  getItemResolution,
  getItemSizeBytes,
  getMissingMonitoredVersions,
  hasMissingMonitoredVersion,
  isItemCutoffUnmet,
  isItemMissing,
  summarizeRootFolderSpace,
  type LibraryMediaItem,
  type LibraryRootFolder,
  type VersionTargetSummary,
} from '@/lib/libraryView'
import {
  DASHBOARD_WIDGET_DEFS,
  useDashboardStore,
  type DashboardWidgetId,
} from '@/stores/dashboard'
import { useAuthStore } from '@/stores/auth'

interface LibraryInfo {
  id: string
  name: string
  media_type: string
  root_folders?: LibraryRootFolder[]
}

interface QueueClientStatus {
  client_id: string
  client_name: string
  ok: boolean
  items_count: number
  error: string | null
}

interface QueueItem {
  client_id: string
  client_name: string
  external_id: string
  title: string
  status: string
  size_bytes: number
  remaining_bytes: number
  progress_pct: number
  download_speed_bps: number
}

interface QueueResponse {
  clients: QueueClientStatus[]
  items: QueueItem[]
}

interface IndexerSummary {
  id: string
  name: string
  enabled: boolean
  last_error?: string | null
}

interface TaskSummary {
  id: string
  name: string
  interval_label?: string
  last_run_at?: string | null
  last_status?: string | null
}

const dashboard = useDashboardStore()
const auth = useAuthStore()

interface OnboardingChecklistResponse {
  state: {
    completed: boolean
    mode: string
    current_step: string
    checklist_dismissed: boolean
  }
  checklist: {
    has_tmdb: boolean
    libraries_count: number
    download_clients_count: number
    indexers_count: number
    media_servers_count: number
    notifications_count: number
  }
}

const onboardingData = ref<OnboardingChecklistResponse | null>(null)
const dismissingChecklist = ref(false)

const setupChecklistItems = computed(() => {
  const c = onboardingData.value?.checklist
  if (!c) return []
  return [
    {
      id: 'tmdb',
      label: 'TMDB Metadata Key',
      done: c.has_tmdb,
      to: '/settings/metadata',
    },
    {
      id: 'libraries',
      label: 'Media Libraries',
      done: c.libraries_count > 0,
      to: '/settings/libraries',
    },
    {
      id: 'downloads',
      label: 'Download Client',
      done: c.download_clients_count > 0,
      to: '/settings/downloads',
    },
    {
      id: 'indexers',
      label: 'Indexers / Prowlarr',
      done: c.indexers_count > 0,
      to: '/settings/indexers',
    },
    {
      id: 'media-servers',
      label: 'Media Server (Plex / Jellyfin)',
      done: c.media_servers_count > 0,
      to: '/settings/media-servers',
    },
    {
      id: 'notifications',
      label: 'Notifications',
      done: c.notifications_count > 0,
      to: '/settings/notifications',
    },
  ]
})

const completedChecklistCount = computed(
  () => setupChecklistItems.value.filter((item) => item.done).length,
)

const showSetupChecklist = computed(() => {
  if (!auth.hasPermission('system.settings')) return false
  if (!onboardingData.value) return false
  if (onboardingData.value.state.checklist_dismissed) return false
  return completedChecklistCount.value < setupChecklistItems.value.length
})

async function loadOnboardingChecklist() {
  if (!auth.hasPermission('system.settings')) return
  try {
    onboardingData.value = await apiFetch<OnboardingChecklistResponse>('/api/v1/auth/onboarding')
  } catch {
    onboardingData.value = null
  }
}

async function dismissSetupChecklist() {
  dismissingChecklist.value = true
  try {
    await apiFetch('/api/v1/auth/onboarding', {
      method: 'PATCH',
      body: JSON.stringify({ checklist_dismissed: true }),
    })
    if (onboardingData.value) {
      onboardingData.value.state.checklist_dismissed = true
    }
  } finally {
    dismissingChecklist.value = false
  }
}

const items = ref<LibraryMediaItem[]>([])
const libraries = ref<LibraryInfo[]>([])
const queue = ref<QueueResponse | null>(null)
const indexers = ref<IndexerSummary[]>([])
const tasks = ref<TaskSummary[]>([])

const loading = ref(false)
const scanning = ref(false)
const scanProgress = ref<{ library_name: string; processed: number; total: number; current_title: string } | null>(null)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

// Customize mode & drag state
const customizing = ref(false)
const draggingId = ref<DashboardWidgetId | null>(null)
const dragOverId = ref<DashboardWidgetId | null>(null)

// Widget-local tabs
const recentTab = ref<'all' | 'movies' | 'tv'>('all')
const triageTab = ref<'missing' | 'upgrades' | 'unmatched'>('missing')

let eventSource: EventSource | null = null

const movieItems = computed(() => items.value.filter((i) => i.media_type === 'movies'))
const tvItems = computed(() => items.value.filter((i) => i.media_type !== 'movies'))

const movieMissingCount = computed(() => movieItems.value.filter(isItemMissing).length)
const movieUpgradeCount = computed(() => movieItems.value.filter(isItemCutoffUnmet).length)

const tvTotalEps = computed(() => tvItems.value.reduce((s, i) => s + (i.episode_count ?? 0), 0))
const tvAvailEps = computed(() => tvItems.value.reduce((s, i) => s + (i.available_episode_count ?? 0), 0))
const tvContinuingCount = computed(() => tvItems.value.filter((i) => i.status.toLowerCase() === 'continuing').length)

const totalStorageBytes = computed(() => items.value.reduce((s, i) => s + getItemSizeBytes(i), 0))

const diskSummary = computed(() =>
  summarizeRootFolderSpace(libraries.value.flatMap((lib) => lib.root_folders ?? [])),
)

function diskUsageTextClass(usedPct: number): string {
  if (usedPct >= 90) return 'text-destructive'
  if (usedPct >= 80) return 'text-amber-700 dark:text-amber-400'
  return 'text-emerald-700 dark:text-emerald-400'
}

function diskUsageBarClass(usedPct: number): string {
  if (usedPct >= 90) return 'bg-destructive'
  if (usedPct >= 80) return 'bg-amber-400'
  return 'bg-primary'
}

const activeQueueItems = computed(() =>
  (queue.value?.items ?? []).filter((i) => {
    const s = i.status.toLowerCase()
    return s !== 'completed' && s !== 'seeding' && s !== 'complete' && i.progress_pct < 100
  }),
)

const totalSpeedBps = computed(() =>
  activeQueueItems.value.reduce((s, i) => s + (i.download_speed_bps || 0), 0),
)

interface HealthWarning {
  source: string
  message: string
  to: string
}

const healthWarnings = computed<HealthWarning[]>(() => {
  const list: HealthWarning[] = []
  for (const c of queue.value?.clients ?? []) {
    if (!c.ok) {
      list.push({
        source: c.client_name,
        message: c.error || 'Download client unreachable',
        to: '/settings/downloads',
      })
    }
  }
  for (const idx of indexers.value) {
    if (idx.enabled && idx.last_error) {
      list.push({
        source: idx.name,
        message: idx.last_error,
        to: '/settings/indexers',
      })
    }
  }
  return list
})

const unhealthyIndexersCount = computed(() =>
  indexers.value.filter((idx) => idx.enabled && Boolean(idx.last_error)).length,
)

const totalWarnings = computed(() => healthWarnings.value.length)

const healthCardTarget = computed(() => healthWarnings.value[0]?.to ?? '/settings/system')

const recentlyAdded = computed(() => {
  const filtered = items.value.filter((i) => {
    if (recentTab.value === 'movies') return i.media_type === 'movies'
    if (recentTab.value === 'tv') return i.media_type !== 'movies'
    return true
  })
  return [...filtered]
    .sort((a, b) => (Date.parse(b.created_at || '') || 0) - (Date.parse(a.created_at || '') || 0))
    .slice(0, 14)
})

const missingItems = computed(() =>
  items.value.filter((i) => isItemMissing(i) || hasMissingMonitoredVersion(i)).slice(0, 8),
)
const upgradeItems = computed(() => items.value.filter(isItemCutoffUnmet).slice(0, 8))
const unmatchedItems = computed(() =>
  items.value
    .filter((i) => i.media_type !== 'movies' && i.versions.some((v) => v.files.some((f) => !f.episode_id)))
    .slice(0, 8),
)

function formatVersionLabel(v: VersionTargetSummary): string {
  if (v.edition && !v.label.toLowerCase().includes(v.edition.toLowerCase())) {
    return `${v.label} (${v.edition})`
  }
  return v.label
}

function triageSubtitle(item: LibraryMediaItem): string {
  if (triageTab.value === 'upgrades') {
    const labels = getCutoffUnmetVersions(item).map(formatVersionLabel)
    return labels.join(' · ') || item.media_type
  }
  if (triageTab.value === 'missing') {
    if (item.media_type !== 'movies' && (item.episode_count ?? 0) > 0) {
      return `${item.available_episode_count ?? 0}/${item.episode_count} episodes`
    }
    const missingMonitored = getMissingMonitoredVersions(item)
    const missingVersions = missingMonitored.length > 0
      ? missingMonitored
      : item.versions.filter((v) => v.files.length === 0)
    const labels = missingVersions.map(formatVersionLabel)
    return labels.join(' · ') || item.media_type
  }
  const unmatchedVersions = item.versions.filter((v) => v.files.some((f) => !f.episode_id))
  const labels = unmatchedVersions.map(formatVersionLabel)
  return labels.join(' · ') || item.media_type
}

const upcomingItems = computed(() =>
  items.value
    .filter((i) => i.status.toLowerCase() === 'continuing' || i.status.toLowerCase() === 'announced' || i.status.toLowerCase() === 'in cinemas')
    .slice(0, 8),
)

const libraryStorageRows = computed(() => {
  const total = Math.max(1, totalStorageBytes.value)
  return libraries.value.map((lib) => {
    const libItems = items.value.filter((item) => item.versions.some((v) => v.library_id === lib.id))
    const bytes = libItems.reduce(
      (sum, item) =>
        sum +
        item.versions
          .filter((v) => v.library_id === lib.id)
          .reduce((vs, v) => vs + (v.total_size_bytes || 0), 0),
      0,
    )
    return {
      ...lib,
      count: libItems.length,
      bytes,
      pct: Math.round((bytes / total) * 100),
      disk: summarizeRootFolderSpace(lib.root_folders ?? []),
    }
  })
})

function widgetDef(id: DashboardWidgetId) {
  return DASHBOARD_WIDGET_DEFS.find((d) => d.id === id)
}

function onDragStart(id: DashboardWidgetId) {
  draggingId.value = id
}

function onDragOver(id: DashboardWidgetId, e: DragEvent) {
  if (!draggingId.value || draggingId.value === id) return
  e.preventDefault()
  dragOverId.value = id
}

function onDrop(targetId: DashboardWidgetId) {
  if (draggingId.value && draggingId.value !== targetId) {
    dashboard.reorderById(draggingId.value, targetId)
  }
  draggingId.value = null
  dragOverId.value = null
}

function onDragEnd() {
  draggingId.value = null
  dragOverId.value = null
}

const canManageLibraries = computed(() => auth.hasPermission('library.manage'))
const canViewQueue = computed(() => auth.hasPermission('queue.view'))
const canManageSystem = computed(() => auth.hasPermission('system.settings'))
const runningTaskIds = ref<Record<string, boolean>>({})
let loadDashboardSeq = 0
let noticeTimer: ReturnType<typeof setTimeout> | null = null

async function loadDashboard() {
  const seq = ++loadDashboardSeq
  loading.value = true
  error.value = null
  try {
    const [itemsRes, libsRes, queueRes, idxRes, taskRes] = await Promise.all([
      apiFetch<LibraryMediaItem[]>('/api/v1/library/items').catch(() => []),
      apiFetch<LibraryInfo[]>('/api/v1/libraries').catch(() => []),
      canViewQueue.value
        ? apiFetch<QueueResponse>('/api/v1/downloads/queue').catch(() => null)
        : Promise.resolve(null),
      canManageSystem.value
        ? apiFetch<IndexerSummary[]>('/api/v1/indexers').catch(() => [])
        : Promise.resolve([]),
      canManageSystem.value
        ? apiFetch<TaskSummary[]>('/api/v1/system/tasks').catch(() => [])
        : Promise.resolve([]),
    ])
    if (seq !== loadDashboardSeq) return
    items.value = itemsRes
    libraries.value = libsRes
    queue.value = queueRes
    indexers.value = idxRes
    tasks.value = taskRes
  } catch (err) {
    if (seq !== loadDashboardSeq) return
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load dashboard'
  } finally {
    if (seq === loadDashboardSeq) loading.value = false
  }
}

async function scanAll() {
  if (!canManageLibraries.value || scanning.value) return
  scanning.value = true
  error.value = null
  try {
    await apiFetch('/api/v1/libraries/scan-all?background=true', { method: 'POST' })
  } catch (err) {
    scanning.value = false
    error.value = err instanceof ApiError ? err.displayMessage() : 'Library scan failed'
  }
}

async function runTaskNow(task: TaskSummary) {
  if (!canManageSystem.value || runningTaskIds.value[task.id]) return
  runningTaskIds.value = { ...runningTaskIds.value, [task.id]: true }
  try {
    await apiFetch(`/api/v1/system/tasks/${encodeURIComponent(task.id)}/run`, { method: 'POST' })
    notice.value = `Started task "${task.name}".`
    if (noticeTimer) clearTimeout(noticeTimer)
    noticeTimer = setTimeout(() => {
      notice.value = null
      noticeTimer = null
    }, 3000)
    tasks.value = await apiFetch<TaskSummary[]>('/api/v1/system/tasks').catch(() => tasks.value)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : `Failed to run task "${task.name}"`
  } finally {
    const next = { ...runningTaskIds.value }
    delete next[task.id]
    runningTaskIds.value = next
  }
}

async function syncScanStatus() {
  try {
    const jobs = await apiFetch<
      {
        job_id: string
        library_id: string | null
        library_name: string
        status: string
        processed: number
        total: number
        current_title?: string | null
      }[]
    >('/api/v1/libraries/scan/status')
    const running = jobs.find((j) => j.status === 'running' || j.status === 'queued')
    if (running) {
      scanning.value = true
      scanProgress.value = {
        library_name: running.library_name,
        processed: running.processed,
        total: running.total,
        current_title: running.current_title ?? '',
      }
    } else {
      const wasScanning = scanning.value
      scanning.value = false
      scanProgress.value = null
      if (wasScanning) {
        await loadDashboard()
      }
    }
  } catch {
    // Non-fatal
  }
}

function connectEvents() {
  eventSource?.close()
  eventSource = new EventSource(`${getBasePath()}/api/v1/events`)
  eventSource.addEventListener('connected', () => {
    void syncScanStatus()
  })
  eventSource.addEventListener('scan_started', (ev) => {
    try {
      const payload = JSON.parse((ev as MessageEvent).data)
      scanning.value = true
      scanProgress.value = {
        library_name: payload.library_name,
        processed: 0,
        total: 0,
        current_title: '',
      }
    } catch {
      // ignore
    }
  })
  eventSource.addEventListener('scan_progress', (ev) => {
    try {
      const payload = JSON.parse((ev as MessageEvent).data)
      scanning.value = true
      scanProgress.value = {
        library_name: payload.library_name,
        processed: payload.processed,
        total: payload.total,
        current_title: payload.current_title,
      }
    } catch {
      // ignore
    }
  })
  eventSource.addEventListener('scan_completed', async () => {
    scanning.value = false
    scanProgress.value = null
    await loadDashboard()
  })
  eventSource.addEventListener('scan_failed', (ev) => {
    scanning.value = false
    scanProgress.value = null
    try {
      const payload = JSON.parse((ev as MessageEvent).data)
      error.value = payload.error ? `Scan failed: ${payload.error}` : 'Background library scan failed'
    } catch {
      error.value = 'Background library scan failed'
    }
  })
}

const recentShelfEl = ref<HTMLElement | null>(null)
const canScrollRecentLeft = ref(false)
const canScrollRecentRight = ref(false)
let recentShelfResizeObserver: ResizeObserver | null = null

function updateRecentShelfScroll() {
  const el = recentShelfEl.value
  if (!el) {
    canScrollRecentLeft.value = false
    canScrollRecentRight.value = false
    return
  }
  canScrollRecentLeft.value = el.scrollLeft > 4
  canScrollRecentRight.value = el.scrollLeft + el.clientWidth < el.scrollWidth - 4
}

function setRecentShelfRef(el: Element | ComponentPublicInstance | null) {
  const htmlEl = el instanceof HTMLElement ? el : null
  if (htmlEl === recentShelfEl.value) return
  recentShelfResizeObserver?.disconnect()
  recentShelfResizeObserver = null
  recentShelfEl.value = htmlEl
  if (htmlEl) {
    if (typeof ResizeObserver !== 'undefined') {
      recentShelfResizeObserver = new ResizeObserver(() => updateRecentShelfScroll())
      recentShelfResizeObserver.observe(htmlEl)
    }
    nextTick(updateRecentShelfScroll)
  } else {
    canScrollRecentLeft.value = false
    canScrollRecentRight.value = false
  }
}

function scrollRecentShelf(direction: -1 | 1) {
  const el = recentShelfEl.value
  if (!el) return
  const step = Math.max(240, Math.round(el.clientWidth * 0.8))
  el.scrollBy({ left: direction * step, behavior: 'smooth' })
}

watch(recentTab, () => {
  if (recentShelfEl.value) {
    recentShelfEl.value.scrollLeft = 0
  }
  nextTick(updateRecentShelfScroll)
})

watch(recentlyAdded, () => {
  nextTick(updateRecentShelfScroll)
})

onMounted(() => {
  dashboard.init()
  loadDashboard()
  loadOnboardingChecklist()
  void syncScanStatus()
  connectEvents()
})

onBeforeUnmount(() => {
  eventSource?.close()
  recentShelfResizeObserver?.disconnect()
  recentShelfResizeObserver = null
  if (noticeTimer) clearTimeout(noticeTimer)
})
</script>

<template>
  <div class="w-full space-y-5">
      <!-- Top Bar -->
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 class="text-lg font-semibold tracking-tight">Dashboard</h1>
          <p class="text-xs text-muted-foreground">
            Overview across {{ libraries.length }} {{ libraries.length === 1 ? 'library' : 'libraries' }} · {{ items.length }} indexed titles
          </p>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            :variant="customizing ? 'default' : 'outline'"
            class="h-10 sm:h-8 text-xs"
            @click="customizing = !customizing"
          >
            <SlidersHorizontal class="size-3.5" />
            {{ customizing ? 'Done Customizing' : 'Customize' }}
          </Button>
          <Button
            v-if="canManageLibraries"
            size="sm"
            variant="outline"
            class="h-10 sm:h-8 text-xs"
            :disabled="scanning"
            @click="scanAll"
          >
            <RefreshCw class="size-3.5" :class="{ 'animate-spin': scanning }" />
            {{ scanning ? 'Scanning…' : 'Scan All' }}
          </Button>
          <Button v-if="canViewQueue" as-child size="sm" variant="secondary" class="h-10 sm:h-8 text-xs">
            <RouterLink to="/queue">
              <Download class="size-3.5" />
              Queue
              <Badge v-if="activeQueueItems.length > 0" variant="default" class="ml-0.5 h-4 px-1.5 font-mono text-[10px]">
                {{ activeQueueItems.length }}
              </Badge>
            </RouterLink>
          </Button>
        </div>
      </div>

      <!-- Dismissible Setup Checklist -->
      <Card v-if="showSetupChecklist" class="border-primary/30 bg-card/80">
        <CardHeader class="flex flex-col gap-3 space-y-0 p-4 pb-3 sm:flex-row sm:items-center sm:justify-between sm:p-6 sm:pb-3">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <Sparkles class="size-4 text-primary" />
              Finish Setting Up Marquee
              <Badge variant="secondary" class="font-mono text-[11px]">
                {{ completedChecklistCount }}/{{ setupChecklistItems.length }}
              </Badge>
            </CardTitle>
            <CardDescription class="text-xs">
              Complete any remaining integrations below, or re-open the guided wizard.
            </CardDescription>
          </div>
          <div class="flex shrink-0 flex-wrap items-center gap-2">
            <Button as-child size="sm" variant="outline" class="h-10 sm:h-8 text-xs">
              <RouterLink to="/setup">Open Setup Wizard</RouterLink>
            </Button>
            <Button
              size="sm"
              variant="ghost"
              class="h-10 sm:h-8 text-xs text-muted-foreground"
              :disabled="dismissingChecklist"
              @click="dismissSetupChecklist"
            >
              <X class="size-3.5" />
              Dismiss
            </Button>
          </div>
        </CardHeader>
        <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
          <div class="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
            <RouterLink
              v-for="item in setupChecklistItems"
              :key="item.id"
              :to="item.to"
              class="flex min-h-10 items-center justify-between gap-2 rounded-md border px-3 py-2 text-xs transition-colors hover:bg-accent/50"
              :class="item.done ? 'border-emerald-500/30 bg-emerald-500/5 text-muted-foreground' : 'border-border bg-background'"
            >
              <span class="flex items-center gap-2 font-medium" :class="{ 'line-through': item.done }">
                <CircleCheck v-if="item.done" class="size-4 shrink-0 text-emerald-600 dark:text-emerald-400" />
                <Circle v-else class="size-4 shrink-0 text-muted-foreground" />
                {{ item.label }}
              </span>
              <span class="shrink-0 text-[11px] text-primary">{{ item.done ? 'Done' : 'Set up' }}</span>
            </RouterLink>
          </div>
        </CardContent>
      </Card>

      <!-- Customize Widgets Panel -->
      <Card v-if="customizing" class="border-primary/40 bg-card/80">
        <CardHeader class="flex flex-col gap-3 space-y-0 p-4 pb-3 sm:flex-row sm:items-start sm:justify-between sm:p-6 sm:pb-3">
          <div class="min-w-0">
            <CardTitle class="text-sm">Customize Dashboard</CardTitle>
            <CardDescription class="text-xs">
              Toggle widgets on or off, drag cards below to reorder, or switch between half and full width.
            </CardDescription>
          </div>
          <div class="flex shrink-0 items-center gap-2">
            <Button size="sm" variant="outline" class="h-10 sm:h-7 text-xs" @click="dashboard.resetDefaults()">
              <RotateCcw class="size-3" />
              Reset Defaults
            </Button>
            <Button
              size="icon"
              variant="ghost"
              class="size-10 sm:size-7"
              aria-label="Close customize panel"
              @click="customizing = false"
            >
              <X class="size-4" />
            </Button>
          </div>
        </CardHeader>
        <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
          <div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
            <label
              v-for="w in dashboard.widgets"
              :key="w.id"
              class="flex cursor-pointer items-start gap-2.5 rounded-md border p-2.5 text-xs transition-colors"
              :class="w.enabled ? 'border-primary/60 bg-accent/50' : 'bg-background/40 hover:bg-accent/30'"
            >
              <input
                type="checkbox"
                :checked="w.enabled"
                class="mt-0.5 accent-primary"
                @change="dashboard.toggleWidget(w.id)"
              />
              <div class="min-w-0">
                <p class="font-medium">{{ widgetDef(w.id)?.title }}</p>
                <p class="text-[11px] text-muted-foreground">{{ widgetDef(w.id)?.description }}</p>
              </div>
            </label>
          </div>
        </CardContent>
      </Card>

      <!-- Live Scan Progress Banner -->
      <div v-if="scanning" class="space-y-2 rounded-lg border bg-card p-3 text-xs">
        <div class="flex items-center justify-between gap-2">
          <span class="min-w-0 truncate font-medium">
            Scanning {{ scanProgress?.library_name ?? 'Libraries' }}…
            <span v-if="scanProgress?.current_title" class="text-muted-foreground">
              — {{ scanProgress.current_title }}
            </span>
          </span>
          <span v-if="scanProgress && scanProgress.total > 0" class="shrink-0 font-mono text-muted-foreground">
            {{ scanProgress.processed }} / {{ scanProgress.total }}
          </span>
        </div>
        <div class="h-1.5 w-full overflow-hidden rounded-full bg-muted">
          <div
            class="h-full bg-primary transition-all duration-300"
            :style="{
              width:
                scanProgress && scanProgress.total > 0
                  ? `${Math.min(100, Math.round((scanProgress.processed / scanProgress.total) * 100))}%`
                  : '35%',
            }"
          />
        </div>
      </div>

      <div
        v-if="error"
        role="alert"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-xs text-destructive"
      >
        {{ error }}
      </div>

      <div
        v-if="notice"
        role="status"
        class="rounded-md border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-700 dark:text-emerald-400"
      >
        {{ notice }}
      </div>

      <!-- Initial Loading State -->
      <div
        v-if="loading && items.length === 0 && libraries.length === 0"
        class="flex min-h-[35dvh] items-center justify-center gap-2 rounded-lg border border-dashed text-sm text-muted-foreground"
      >
        <RefreshCw class="size-4 animate-spin" />
        Loading dashboard…
      </div>

      <!-- Empty Dashboard State (if user turned off all widgets) -->
      <div
        v-else-if="dashboard.enabledWidgets.length === 0"
        class="flex min-h-[35dvh] flex-col items-center justify-center rounded-lg border border-dashed p-10 text-center"
      >
        <p class="text-sm font-medium">No dashboard widgets enabled</p>
        <p class="mt-1 text-xs text-muted-foreground">Click Customize above to add widgets to your dashboard.</p>
        <Button size="sm" class="mt-3 h-10 sm:h-8" @click="customizing = true">Customize Dashboard</Button>
      </div>

      <!-- Modular 2-Column Draggable Widget Grid -->
      <div v-else class="grid grid-cols-1 gap-5 xl:grid-cols-2">
        <div
          v-for="w in dashboard.enabledWidgets"
          :key="w.id"
          :draggable="customizing"
          class="min-w-0 transition-all"
          :class="[
            w.width === 'full' ? 'xl:col-span-2' : 'xl:col-span-1',
            customizing ? 'rounded-lg ring-1 ring-border/80' : '',
            dragOverId === w.id ? 'ring-2 ring-primary' : '',
          ]"
          @dragstart="onDragStart(w.id)"
          @dragover="onDragOver(w.id, $event)"
          @drop="onDrop(w.id)"
          @dragend="onDragEnd"
        >
          <!-- Widget Customize Toolbar -->
          <div
            v-if="customizing"
            class="flex items-center justify-between gap-2 rounded-t-lg border-x border-t bg-muted/60 px-3 py-1.5 text-xs"
          >
            <div class="flex items-center gap-1.5 font-medium">
              <GripVertical class="size-3.5 cursor-grab text-muted-foreground" />
              <span>{{ widgetDef(w.id)?.title }}</span>
            </div>
            <div class="flex items-center gap-1">
              <button
                type="button"
                class="flex size-10 sm:size-7 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
                :title="w.width === 'full' ? 'Switch to half width' : 'Switch to full width'"
                :aria-label="w.width === 'full' ? `Switch ${widgetDef(w.id)?.title} to half width` : `Switch ${widgetDef(w.id)?.title} to full width`"
                @click="dashboard.setWidgetWidth(w.id, w.width === 'full' ? 'half' : 'full')"
              >
                <Columns2 v-if="w.width === 'full'" class="size-3.5" />
                <Square v-else class="size-3.5" />
              </button>
              <button
                type="button"
                class="flex size-10 sm:size-7 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
                title="Move earlier"
                :aria-label="`Move ${widgetDef(w.id)?.title} earlier`"
                @click="dashboard.moveWidget(w.id, -1)"
              >
                <ArrowUp class="size-3.5" />
              </button>
              <button
                type="button"
                class="flex size-10 sm:size-7 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
                title="Move later"
                :aria-label="`Move ${widgetDef(w.id)?.title} later`"
                @click="dashboard.moveWidget(w.id, 1)"
              >
                <ArrowDown class="size-3.5" />
              </button>
              <button
                type="button"
                class="flex size-10 sm:size-7 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-destructive"
                title="Hide widget"
                :aria-label="`Hide ${widgetDef(w.id)?.title}`"
                @click="dashboard.toggleWidget(w.id)"
              >
                <X class="size-3.5" />
              </button>
            </div>
          </div>

          <!-- WIDGET: KPI SUMMARY STRIP -->
          <div v-if="w.id === 'kpi'" class="grid grid-cols-2 gap-3 lg:grid-cols-5">
            <Card class="p-3.5">
              <div class="flex items-center justify-between text-xs text-muted-foreground">
                <span class="flex items-center gap-1.5"><Film class="size-3.5" /> Movies</span>
                <span v-if="movieItems.length > 0" class="font-mono text-emerald-700 dark:text-emerald-400">
                  {{ Math.round(((movieItems.length - movieMissingCount) / movieItems.length) * 100) }}%
                </span>
              </div>
              <div class="mt-1.5 font-mono text-xl font-bold">{{ movieItems.length }}</div>
              <p class="mt-1 truncate text-xs text-muted-foreground">
                {{ movieMissingCount }} missing · {{ movieUpgradeCount }} upgrades
              </p>
            </Card>

            <Card class="p-3.5">
              <div class="flex items-center justify-between text-xs text-muted-foreground">
                <span class="flex items-center gap-1.5"><Tv class="size-3.5" /> TV &amp; Anime</span>
                <span v-if="tvTotalEps > 0" class="font-mono text-emerald-700 dark:text-emerald-400">
                  {{ Math.round((tvAvailEps / tvTotalEps) * 100) }}%
                </span>
              </div>
              <div class="mt-1.5 font-mono text-xl font-bold">{{ tvItems.length }}</div>
              <p class="mt-1 truncate text-xs text-muted-foreground">
                {{ tvAvailEps }}/{{ tvTotalEps }} eps · {{ tvContinuingCount }} airing
              </p>
            </Card>

            <RouterLink to="/queue" class="block">
              <Card class="h-full p-3.5 transition-colors hover:border-primary/50">
                <div class="flex items-center justify-between text-xs text-muted-foreground">
                  <span class="flex items-center gap-1.5"><Download class="size-3.5" /> Active Queue</span>
                  <span v-if="activeQueueItems.length > 0" class="font-mono text-emerald-700 dark:text-emerald-400">Live</span>
                </div>
                <div class="mt-1.5 font-mono text-xl font-bold">
                  {{ activeQueueItems.length }}
                  <span v-if="totalSpeedBps > 0" class="text-xs font-normal text-muted-foreground">
                    {{ formatBytes(totalSpeedBps) }}/s
                  </span>
                </div>
                <p class="mt-1 truncate text-xs text-muted-foreground">
                  {{ (queue?.clients ?? []).length }} connected {{ (queue?.clients ?? []).length === 1 ? 'client' : 'clients' }}
                </p>
              </Card>
            </RouterLink>

            <Card class="p-3.5">
              <div class="flex items-center justify-between gap-2 text-xs text-muted-foreground">
                <span class="flex items-center gap-1.5"><HardDrive class="size-3.5 shrink-0" /> Storage</span>
                <span
                  v-if="diskSummary"
                  class="shrink-0 font-mono"
                  :class="diskUsageTextClass(diskSummary.usedPct)"
                >
                  {{ diskSummary.usedPct }}% used
                </span>
                <span v-else class="shrink-0 font-mono">{{ libraries.length }} libs</span>
              </div>
              <div class="mt-1.5 font-mono text-xl font-bold">{{ formatBytes(totalStorageBytes) }}</div>
              <p class="mt-1 truncate text-xs text-muted-foreground">
                <template v-if="diskSummary">
                  {{ formatBytes(diskSummary.freeBytes) }} free · {{ formatBytes(diskSummary.totalBytes) }} total
                </template>
                <template v-else>Indexed media on disk</template>
              </p>
            </Card>

            <RouterLink
              :to="healthCardTarget"
              class="col-span-2 block lg:col-span-1"
              :title="healthWarnings.map((w) => `${w.source}: ${w.message}`).join('\n') || 'All services healthy'"
            >
              <Card class="h-full p-3.5 transition-colors hover:border-primary/50">
                <div class="flex items-center justify-between text-xs text-muted-foreground">
                  <span>Health</span>
                  <span
                    class="font-mono"
                    :class="totalWarnings > 0 ? 'text-amber-700 dark:text-amber-400' : 'text-emerald-700 dark:text-emerald-400'"
                  >
                    {{ totalWarnings > 0 ? `${totalWarnings} warn` : 'OK' }}
                  </span>
                </div>
                <div class="mt-1.5 text-xl font-bold">
                  {{ totalWarnings > 0 ? 'Attention' : 'Healthy' }}
                </div>
                <p
                  class="mt-1 truncate text-xs"
                  :class="totalWarnings > 0 ? 'text-amber-700 dark:text-amber-400' : 'text-muted-foreground'"
                >
                  {{
                    healthWarnings[0]
                      ? `${healthWarnings[0].source}: ${healthWarnings[0].message}`
                      : `${indexers.filter((i) => i.enabled).length} active indexers`
                  }}
                </p>
              </Card>
            </RouterLink>
          </div>

          <!-- WIDGET: RECENTLY ADDED SHELF -->
          <Card v-else-if="w.id === 'recent'">
            <CardHeader class="flex flex-col gap-2.5 space-y-0 p-4 pb-3 sm:flex-row sm:flex-wrap sm:items-center sm:justify-between sm:p-6 sm:pb-3">
              <div class="flex flex-wrap items-center gap-2.5 sm:gap-3">
                <CardTitle class="text-sm">Recently Added</CardTitle>
                <div class="flex items-center rounded-md border bg-background p-0.5 text-xs">
                  <button
                    v-for="tab in ([
                      { value: 'all', label: 'All' },
                      { value: 'movies', label: 'Movies' },
                      { value: 'tv', label: 'TV' },
                    ] as const)"
                    :key="tab.value"
                    type="button"
                    class="h-10 cursor-pointer rounded px-2.5 transition-colors sm:h-7 sm:px-2"
                    :class="recentTab === tab.value ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
                    @click="recentTab = tab.value"
                  >
                    {{ tab.label }}
                  </button>
                </div>
              </div>
              <div class="flex items-center justify-between gap-2 sm:justify-end">
                <div
                  v-if="canScrollRecentLeft || canScrollRecentRight"
                  class="hidden items-center gap-1 sm:flex"
                >
                  <Button
                    size="icon"
                    variant="outline"
                    class="size-7"
                    :disabled="!canScrollRecentLeft"
                    aria-label="Scroll recently added left"
                    @click="scrollRecentShelf(-1)"
                  >
                    <ChevronLeft class="size-4" />
                  </Button>
                  <Button
                    size="icon"
                    variant="outline"
                    class="size-7"
                    :disabled="!canScrollRecentRight"
                    aria-label="Scroll recently added right"
                    @click="scrollRecentShelf(1)"
                  >
                    <ChevronRight class="size-4" />
                  </Button>
                </div>
                <RouterLink
                  v-if="libraries[0]"
                  :to="`/library/${libraries[0].id}`"
                  class="text-xs text-muted-foreground hover:text-foreground"
                >
                  Browse libraries →
                </RouterLink>
              </div>
            </CardHeader>
            <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
              <div v-if="recentlyAdded.length === 0" class="py-6 text-center text-xs text-muted-foreground">
                No media indexed yet. Add a library in Settings → Libraries to get started.
              </div>
              <div v-else class="relative">
                <!-- Edge Fade Gradients -->
                <div
                  v-if="canScrollRecentLeft"
                  aria-hidden="true"
                  class="pointer-events-none absolute inset-y-0 left-0 z-10 w-8 bg-gradient-to-r from-card to-transparent"
                />
                <div
                  v-if="canScrollRecentRight"
                  aria-hidden="true"
                  class="pointer-events-none absolute inset-y-0 right-0 z-10 w-10 bg-gradient-to-l from-card to-transparent"
                />
                <div
                  :ref="setRecentShelfRef"
                  class="scrollbar-none flex snap-x snap-mandatory gap-3 overflow-x-auto scroll-smooth"
                  @scroll.passive="updateRecentShelfScroll"
                >
                  <RouterLink
                    v-for="item in recentlyAdded"
                    :key="item.id"
                    :to="`/media/${item.id}`"
                    class="group w-28 shrink-0 snap-start overflow-hidden rounded-md border bg-background transition-colors hover:border-primary/60 sm:w-32 md:w-36"
                  >
                    <div class="relative aspect-[2/3] w-full bg-muted">
                      <img
                        v-if="item.poster_url"
                        :src="item.poster_url"
                        :alt="item.title"
                        class="h-full w-full object-cover transition-transform duration-300 group-hover:scale-105"
                        loading="lazy"
                      />
                      <div v-else class="flex h-full items-center justify-center p-2 text-center text-[11px] text-muted-foreground">
                        {{ item.title }}
                      </div>
                      <div class="absolute right-1.5 top-1.5 flex flex-col items-end gap-1">
                        <Badge v-if="getItemResolution(item)" variant="secondary" class="bg-background/85 px-1.5 py-0 text-[10px] backdrop-blur-xs">
                          {{ getItemResolution(item) }}
                        </Badge>
                        <Badge v-if="getItemHdr(item)" variant="secondary" class="bg-background/85 px-1.5 py-0 text-[10px] text-amber-700 dark:text-amber-400 backdrop-blur-xs">
                          {{ getItemHdr(item) }}
                        </Badge>
                      </div>
                    </div>
                    <div class="p-2">
                      <p class="truncate text-xs font-medium">{{ item.title }}</p>
                      <p class="mt-0.5 truncate text-[11px] text-muted-foreground">
                        {{ item.year || '—' }} · {{ formatRelativeDate(item.created_at) }}
                      </p>
                    </div>
                  </RouterLink>
                </div>
              </div>
            </CardContent>
          </Card>

          <!-- WIDGET: ACTIVE DOWNLOADS & QUEUE -->
          <Card v-else-if="w.id === 'queue'">
            <CardHeader class="flex-row flex-wrap items-center justify-between gap-2 space-y-0 p-4 pb-3 sm:p-6 sm:pb-3">
              <div class="flex items-center gap-2">
                <CardTitle class="text-sm">Active Downloads &amp; Queue</CardTitle>
                <Badge variant="secondary" class="font-mono text-[11px]">{{ activeQueueItems.length }}</Badge>
              </div>
              <RouterLink to="/queue" class="text-xs text-muted-foreground hover:text-foreground">
                Open Full Queue →
              </RouterLink>
            </CardHeader>
            <CardContent class="space-y-2.5 p-4 pt-0 text-xs sm:p-6 sm:pt-0">
              <div v-if="activeQueueItems.length === 0" class="py-4 text-center text-muted-foreground">
                No active downloads right now.
              </div>
              <div
                v-for="item in activeQueueItems.slice(0, 5)"
                :key="`${item.client_id}:${item.external_id}`"
                class="space-y-1.5 rounded-md border bg-background/50 p-2.5"
              >
                <div class="flex items-center justify-between gap-2">
                  <span class="truncate font-medium">{{ item.title }}</span>
                  <span class="shrink-0 font-mono text-[11px] text-muted-foreground">
                    {{ Math.round(item.progress_pct) }}%
                  </span>
                </div>
                <div class="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                  <div class="h-full bg-primary" :style="{ width: `${Math.min(100, item.progress_pct)}%` }" />
                </div>
                <div class="flex items-center justify-between text-[11px] text-muted-foreground">
                  <span>{{ item.client_name }} · {{ item.status }}</span>
                  <span class="font-mono">{{ formatBytes(item.download_speed_bps) }}/s</span>
                </div>
              </div>
            </CardContent>
          </Card>

          <!-- WIDGET: NEEDS ATTENTION (TRIAGE) -->
          <Card v-else-if="w.id === 'triage'">
            <CardHeader class="flex-row flex-wrap items-center justify-between gap-2 space-y-0 p-4 pb-3 sm:p-6 sm:pb-3">
              <CardTitle class="text-sm">Needs Attention</CardTitle>
              <div class="scrollbar-none max-w-full overflow-x-auto">
                <div class="flex w-max items-center rounded-md border bg-background p-0.5 text-xs whitespace-nowrap">
                  <button
                    type="button"
                    class="min-h-10 sm:min-h-7 cursor-pointer rounded px-2.5 py-1 transition-colors"
                    :class="triageTab === 'missing' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
                    @click="triageTab = 'missing'"
                  >
                    Missing ({{ missingItems.length }})
                  </button>
                  <button
                    type="button"
                    class="min-h-10 sm:min-h-7 cursor-pointer rounded px-2.5 py-1 transition-colors"
                    :class="triageTab === 'upgrades' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
                    @click="triageTab = 'upgrades'"
                  >
                    Upgrades ({{ upgradeItems.length }})
                  </button>
                  <button
                    type="button"
                    class="min-h-10 sm:min-h-7 cursor-pointer rounded px-2.5 py-1 transition-colors"
                    :class="triageTab === 'unmatched' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
                    @click="triageTab = 'unmatched'"
                  >
                    Unmatched ({{ unmatchedItems.length }})
                  </button>
                </div>
              </div>
            </CardHeader>
            <CardContent class="space-y-1 p-4 pt-0 text-xs sm:p-6 sm:pt-0">
              <div
                v-if="
                  (triageTab === 'missing' && missingItems.length === 0) ||
                  (triageTab === 'upgrades' && upgradeItems.length === 0) ||
                  (triageTab === 'unmatched' && unmatchedItems.length === 0)
                "
                class="py-6 text-center text-muted-foreground"
              >
                Nothing needs attention in this category.
              </div>
              <RouterLink
                v-for="item in triageTab === 'missing' ? missingItems : triageTab === 'upgrades' ? upgradeItems : unmatchedItems"
                :key="item.id"
                :to="`/media/${item.id}`"
                class="flex items-center justify-between gap-3 rounded-md px-2.5 py-2 transition-colors hover:bg-accent/50"
              >
                <div class="min-w-0">
                  <p class="truncate font-medium">
                    {{ item.title }} <span v-if="item.year" class="text-muted-foreground">({{ item.year }})</span>
                  </p>
                  <p class="truncate text-[11px] text-muted-foreground">
                    {{ triageSubtitle(item) }}
                  </p>
                </div>
                <Badge variant="outline" class="shrink-0 text-[10px]">Inspect →</Badge>
              </RouterLink>
            </CardContent>
          </Card>

          <!-- WIDGET: STORAGE & LIBRARIES -->
          <Card v-else-if="w.id === 'storage'">
            <CardHeader class="flex flex-wrap items-center justify-between gap-2 space-y-0 p-4 pb-3 sm:p-6 sm:pb-3">
              <CardTitle class="text-sm">Storage &amp; Libraries</CardTitle>
              <span class="font-mono text-xs text-muted-foreground">
                {{ formatBytes(totalStorageBytes) }}
                <template v-if="diskSummary"> · {{ formatBytes(diskSummary.freeBytes) }} free</template>
              </span>
            </CardHeader>
            <CardContent class="space-y-3 p-4 pt-0 text-xs sm:p-6 sm:pt-0">
              <div
                v-if="diskSummary"
                class="space-y-1.5 rounded-md border bg-background/50 p-2.5"
              >
                <div class="flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5">
                  <span class="font-medium">
                    Disk Space
                    <span v-if="diskSummary.volumeCount > 1" class="font-normal text-muted-foreground">
                      ({{ diskSummary.volumeCount }} volumes)
                    </span>
                  </span>
                  <span class="font-mono text-muted-foreground">
                    <span :class="diskUsageTextClass(diskSummary.usedPct)">
                      {{ formatBytes(diskSummary.freeBytes) }} free
                    </span>
                    / {{ formatBytes(diskSummary.totalBytes) }}
                  </span>
                </div>
                <div class="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                  <div
                    class="h-full transition-all"
                    :class="diskUsageBarClass(diskSummary.usedPct)"
                    :style="{ width: `${Math.min(100, Math.max(2, diskSummary.usedPct))}%` }"
                  />
                </div>
              </div>

              <div v-if="libraryStorageRows.length === 0" class="py-4 text-center text-muted-foreground">
                No libraries configured yet.
              </div>
              <RouterLink
                v-for="lib in libraryStorageRows"
                :key="lib.id"
                :to="`/library/${lib.id}`"
                class="block space-y-1.5 rounded-md p-1.5 transition-colors hover:bg-accent/40"
              >
                <div class="flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5">
                  <span class="min-w-0 truncate font-medium">{{ lib.name }}</span>
                  <span class="shrink-0 font-mono text-muted-foreground">
                    {{ lib.count }} titles · {{ formatBytes(lib.bytes) }}
                    <template v-if="lib.disk"> · {{ formatBytes(lib.disk.freeBytes) }} free</template>
                  </span>
                </div>
                <div class="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                  <div class="h-full bg-primary" :style="{ width: `${Math.max(2, lib.pct)}%` }" />
                </div>
              </RouterLink>
            </CardContent>
          </Card>

          <!-- WIDGET: SERVICES & INTEGRATIONS -->
          <Card v-else-if="w.id === 'services'">
            <CardHeader class="flex-row flex-wrap items-center justify-between gap-2 space-y-0 p-4 pb-3 sm:p-6 sm:pb-3">
              <CardTitle class="text-sm">Services &amp; Integrations</CardTitle>
              <RouterLink to="/settings/downloads" class="text-xs text-muted-foreground hover:text-foreground">
                Configure →
              </RouterLink>
            </CardHeader>
            <CardContent class="space-y-2 p-4 pt-0 text-xs sm:p-6 sm:pt-0">
              <div
                v-for="c in queue?.clients ?? []"
                :key="c.client_id"
                class="space-y-0.5 py-1"
              >
                <div class="flex items-center justify-between gap-2">
                  <span class="flex min-w-0 items-center gap-2">
                    <span class="size-2 shrink-0 rounded-full" :class="c.ok ? 'bg-emerald-400' : 'bg-destructive'" />
                    <span class="truncate">{{ c.client_name }}</span>
                  </span>
                  <span class="shrink-0 font-mono" :class="c.ok ? 'text-muted-foreground' : 'text-destructive'">
                    {{ c.ok ? `${c.items_count} queued` : 'Offline' }}
                  </span>
                </div>
                <p v-if="!c.ok && c.error" class="truncate pl-4 text-[11px] text-destructive" :title="c.error">
                  {{ c.error }}
                </p>
              </div>
              <div class="space-y-1 py-1">
                <div class="flex items-center justify-between gap-2">
                  <span class="flex min-w-0 items-center gap-2">
                    <span
                      class="size-2 shrink-0 rounded-full"
                      :class="unhealthyIndexersCount > 0 ? 'bg-amber-400' : 'bg-emerald-400'"
                    />
                    <span class="truncate">Indexers</span>
                  </span>
                  <RouterLink
                    to="/settings/indexers"
                    class="shrink-0 font-mono hover:underline"
                    :class="unhealthyIndexersCount > 0 ? 'text-amber-700 dark:text-amber-400' : 'text-muted-foreground'"
                  >
                    {{
                      unhealthyIndexersCount > 0
                        ? `${unhealthyIndexersCount} warning${unhealthyIndexersCount === 1 ? '' : 's'}`
                        : `${indexers.filter((i) => i.enabled).length} enabled`
                    }}
                  </RouterLink>
                </div>
                <p
                  v-for="idx in indexers.filter((i) => i.enabled && i.last_error)"
                  :key="idx.id"
                  class="line-clamp-2 break-words pl-4 text-[11px] text-amber-700 dark:text-amber-400"
                >
                  {{ idx.name }}: {{ idx.last_error }}
                </p>
              </div>
              <p v-if="(queue?.clients ?? []).length === 0 && indexers.length === 0" class="py-3 text-center text-muted-foreground">
                No download clients or indexers configured yet.
              </p>
            </CardContent>
          </Card>

          <!-- WIDGET: UPCOMING RELEASES -->
          <Card v-else-if="w.id === 'upcoming'">
            <CardHeader class="p-4 pb-3 sm:p-6 sm:pb-3">
              <CardTitle class="text-sm">Continuing &amp; Upcoming</CardTitle>
            </CardHeader>
            <CardContent class="space-y-1 p-4 pt-0 text-xs sm:p-6 sm:pt-0">
              <div v-if="upcomingItems.length === 0" class="py-4 text-center text-muted-foreground">
                No continuing series or upcoming releases tracked.
              </div>
              <RouterLink
                v-for="item in upcomingItems"
                :key="item.id"
                :to="`/media/${item.id}`"
                class="flex min-h-10 sm:min-h-8 items-center justify-between gap-2 rounded-md px-2 py-2 sm:py-1.5 transition-colors hover:bg-accent/50"
              >
                <span class="truncate font-medium">{{ item.title }}</span>
                <Badge variant="outline" class="shrink-0 text-[10px] capitalize">{{ item.status }}</Badge>
              </RouterLink>
            </CardContent>
          </Card>

          <!-- WIDGET: BACKGROUND TASKS -->
          <Card v-else-if="w.id === 'activity'">
            <CardHeader class="flex-row flex-wrap items-center justify-between gap-2 space-y-0 p-4 pb-3 sm:p-6 sm:pb-3">
              <CardTitle class="text-sm">Background Tasks</CardTitle>
              <RouterLink
                v-if="canManageSystem"
                to="/settings/system"
                class="text-xs text-muted-foreground hover:text-foreground"
              >
                System →
              </RouterLink>
            </CardHeader>
            <CardContent class="space-y-1.5 p-4 pt-0 text-xs sm:p-6 sm:pt-0">
              <div v-if="tasks.length === 0" class="py-4 text-center text-muted-foreground">
                {{ canManageSystem ? 'No scheduled tasks reported.' : 'Requires system settings permission.' }}
              </div>
              <div
                v-for="t in tasks.slice(0, 6)"
                :key="t.id"
                class="flex items-center justify-between gap-2 py-1"
              >
                <div class="min-w-0">
                  <p class="truncate font-medium">{{ t.name }}</p>
                  <p class="text-[11px] text-muted-foreground">
                    {{ t.last_run_at ? `Last run ${formatRelativeDate(t.last_run_at)}` : 'Never run' }}
                  </p>
                </div>
                <Button
                  v-if="canManageSystem"
                  size="icon"
                  variant="ghost"
                  class="size-10 sm:size-7 shrink-0"
                  title="Run now"
                  :aria-label="`Run ${t.name} now`"
                  :disabled="Boolean(runningTaskIds[t.id])"
                  @click="runTaskNow(t)"
                >
                  <RefreshCw v-if="runningTaskIds[t.id]" class="size-3.5 animate-spin" />
                  <Play v-else class="size-3.5" />
                </Button>
              </div>
            </CardContent>
          </Card>
        </div>
      </div>
  </div>
</template>

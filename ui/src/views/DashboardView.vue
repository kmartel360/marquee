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
  Plus,
  RefreshCw,
  RotateCcw,
  SlidersHorizontal,
  Sparkles,
  Square,
  Tv,
  X,
} from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch, type ComponentPublicInstance } from 'vue'
import { useI18n } from 'vue-i18n'
import { RouterLink } from 'vue-router'
import AddMediaModal, { type AddMediaCandidate } from '@/components/AddMediaModal.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { formatApiError } from '@/i18n/errors'
import { ApiError, apiFetch, getBasePath } from '@/lib/api'
import { formatRelativeTime, posterThumbUrl } from '@/lib/format'
import {
  formatBytes,
  summarizeRootFolderSpace,
  type LibraryRootFolder,
} from '@/lib/libraryView'
import {
  useDashboardStore,
  type DashboardPresetId,
  type DashboardWidgetId,
} from '@/stores/dashboard'
import type { SearchLibraryItem, SearchLibraryOption } from '@/lib/search'
import { useAuthStore } from '@/stores/auth'

interface LibraryInfo extends SearchLibraryOption {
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

const { t, locale } = useI18n()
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
      label: t('dashboard.checklist.tmdb'),
      done: c.has_tmdb,
      to: '/settings/metadata',
    },
    {
      id: 'libraries',
      label: t('dashboard.checklist.libraries'),
      done: c.libraries_count > 0,
      to: '/settings/libraries',
    },
    {
      id: 'downloads',
      label: t('dashboard.checklist.downloads'),
      done: c.download_clients_count > 0,
      to: '/settings/downloads',
    },
    {
      id: 'indexers',
      label: t('dashboard.checklist.indexers'),
      done: c.indexers_count > 0,
      to: '/settings/indexers',
    },
    {
      id: 'media-servers',
      label: t('dashboard.checklist.mediaServers'),
      done: c.media_servers_count > 0,
      to: '/settings/media-servers',
    },
    {
      id: 'notifications',
      label: t('dashboard.checklist.notifications'),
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

interface DashboardKpi {
  movies_total: number
  movies_on_disk: number
  movies_wanted: number
  tv_shows_total: number
  tv_episodes_total: number
  tv_episodes_on_disk: number
  total_files: number
  total_size_bytes: number
  free_disk_bytes: number
  total_disk_bytes: number
  unmatched_count: number
  health_error_count: number
  health_warning_count: number
}

interface DashboardRecentItem {
  id: string
  title: string
  year: number | null
  media_type: string
  poster_url: string | null
  status: string
  quality_badge: string | null
  has_file: boolean
  created_at: string
}

interface DashboardTriageItem {
  id: string
  title: string
  year: number | null
  media_type: string
  tmdb_id: number | null
  subtitle: string
}

interface DashboardLibraryStorage {
  id: string
  name: string
  media_type: string
  item_count: number
  file_count: number
  size_bytes: number
}

interface DashboardActivityEntry {
  id: string
  event_type: string
  media_item_id: string | null
  source_title: string
  quality: string | null
  indexer_name: string | null
  download_client_name: string | null
  reason: string | null
  transfer_method: string | null
  relative_path: string | null
  created_at: string
}

interface DashboardHealthIssue {
  id: string
  severity: string
  source: string
  message: string
  action_url?: string | null
}

interface DashboardServicesSummary {
  download_clients_total: number
  download_clients_enabled: number
  download_clients_error: number
  indexers_total: number
  indexers_enabled: number
  indexers_backoff: number
  media_servers_total: number
  media_servers_enabled: number
  media_servers_error: number
  health_issues: DashboardHealthIssue[]
}

interface DashboardOverviewResponse {
  kpi: DashboardKpi
  recently_added: DashboardRecentItem[]
  triage: {
    missing_total: number
    missing: DashboardTriageItem[]
    upgrades_total: number
    upgrades: DashboardTriageItem[]
    unmatched_total: number
    unmatched: DashboardTriageItem[]
  }
  storage_libraries: DashboardLibraryStorage[]
  recent_activity: DashboardActivityEntry[]
  services: DashboardServicesSummary
}

interface CalendarEventItem {
  id: string
  kind: string
  media_type: string
  release_kind: string
  date: string
  media_item_id: string
  media_title: string
  year: number | null
  network_name: string | null
  season_number: number | null
  episode_number: number | null
  episode_title: string | null
}

interface DiscoverItem {
  tmdb_id: number
  media_type: string
  title: string
  year: number | null
  release_date: string | null
  overview: string | null
  poster_url: string | null
  vote_average: number | null
  in_library: boolean
  media_item_id: string | null
  has_file: boolean
  reason: string | null
}

interface DiscoverShelvesResponse {
  tmdb_configured: boolean
  plex_synced: boolean
  shelves: { key: string; items: DiscoverItem[] }[]
}

const overview = ref<DashboardOverviewResponse | null>(null)
const calendarEvents = ref<CalendarEventItem[]>([])
const discoverData = ref<DiscoverShelvesResponse | null>(null)
const loadingDiscover = ref(false)
const discoverTab = ref<'foryou' | 'digital' | 'theaters' | 'physical' | 'tv'>('foryou')
const addModalTarget = ref<AddMediaCandidate | null>(null)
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
const showAddModal = ref(false)

// Widget-local tabs
const recentTab = ref<'all' | 'movies' | 'tv'>('all')
const triageTab = ref<'missing' | 'upgrades' | 'unmatched'>('missing')

let eventSource: EventSource | null = null

const totalIndexedTitles = computed(() =>
  (overview.value?.kpi?.movies_total ?? 0) + (overview.value?.kpi?.tv_shows_total ?? 0),
)
const movieTotalCount = computed(() => overview.value?.kpi?.movies_total ?? 0)
const movieMissingCount = computed(() => overview.value?.kpi?.movies_wanted ?? 0)
const movieOnDiskCount = computed(() => overview.value?.kpi?.movies_on_disk ?? 0)
const tvShowsCount = computed(() => overview.value?.kpi?.tv_shows_total ?? 0)
const tvTotalEps = computed(() => overview.value?.kpi?.tv_episodes_total ?? 0)
const tvAvailEps = computed(() => overview.value?.kpi?.tv_episodes_on_disk ?? 0)
const unmatchedTotalCount = computed(() => overview.value?.kpi?.unmatched_count ?? 0)

const totalStorageBytes = computed(() => overview.value?.kpi?.total_size_bytes ?? 0)

const diskSummary = computed(() => {
  const kpi = overview.value?.kpi
  if (kpi && kpi.total_disk_bytes > 0) {
    const usedBytes = Math.max(0, kpi.total_disk_bytes - kpi.free_disk_bytes)
    const usedPct = Math.min(100, Math.round((usedBytes / kpi.total_disk_bytes) * 100))
    return {
      freeBytes: kpi.free_disk_bytes,
      totalBytes: kpi.total_disk_bytes,
      usedBytes,
      usedPct,
      volumeCount: libraries.value.length || 1,
    }
  }
  return summarizeRootFolderSpace(libraries.value.flatMap((lib) => lib.root_folders ?? []))
})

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
  for (const issue of overview.value?.services.health_issues ?? []) {
    list.push({
      source: issue.source,
      message: issue.message,
      to: issue.action_url || '/settings/system',
    })
  }
  for (const c of queue.value?.clients ?? []) {
    if (!c.ok && !list.some((w) => w.source === c.client_name)) {
      list.push({
        source: c.client_name,
        message: c.error || t('dashboard.clientUnreachable'),
        to: '/settings/downloads',
      })
    }
  }
  for (const idx of indexers.value) {
    if (idx.enabled && idx.last_error && !list.some((w) => w.source === idx.name)) {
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
  Math.max(
    overview.value?.services.indexers_backoff ?? 0,
    indexers.value.filter((idx) => idx.enabled && Boolean(idx.last_error)).length,
  ),
)

const totalWarnings = computed(() => healthWarnings.value.length)

const healthCardTarget = computed(() => {
  if (healthWarnings.value[0]?.to) return healthWarnings.value[0].to
  if (unmatchedTotalCount.value > 0) return '/unmatched'
  return '/settings/system'
})

const recentlyAdded = computed(() => {
  const list = overview.value?.recently_added ?? []
  return list.filter((i) => {
    if (recentTab.value === 'movies') return i.media_type === 'movies'
    if (recentTab.value === 'tv') return i.media_type !== 'movies'
    return true
  })
})

const missingTotal = computed(() => overview.value?.triage.missing_total ?? 0)
const upgradesTotal = computed(() => overview.value?.triage.upgrades_total ?? 0)
const unmatchedItemsTotal = computed(() => overview.value?.triage.unmatched_total ?? 0)

const activeTriageTotal = computed(() => {
  if (triageTab.value === 'missing') return missingTotal.value
  if (triageTab.value === 'upgrades') return upgradesTotal.value
  return unmatchedItemsTotal.value
})

const activeTriageItems = computed<DashboardTriageItem[]>(() => {
  if (!overview.value) return []
  if (triageTab.value === 'missing') return overview.value.triage.missing
  if (triageTab.value === 'upgrades') return overview.value.triage.upgrades
  return overview.value.triage.unmatched
})

const overnightActivity = computed(() => overview.value?.recent_activity ?? [])

function activityDotClass(eventType: string): string {
  const e = eventType.toLowerCase()
  if (e === 'imported' || e === 'relocated') return 'bg-emerald-500'
  if (e === 'upgraded') return 'bg-primary'
  if (e === 'grabbed') return 'bg-sky-500'
  if (e === 'failed' || e === 'blocklisted' || e === 'import_failed') return 'bg-destructive'
  return 'bg-muted-foreground'
}

function activitySummary(entry: DashboardActivityEntry): string {
  const parts: string[] = []
  if (entry.reason) {
    parts.push(entry.reason)
  } else if (entry.transfer_method) {
    parts.push(`${entry.event_type} (${entry.transfer_method})`)
  } else {
    parts.push(entry.event_type)
  }
  if (entry.quality) parts.push(entry.quality)
  if (entry.download_client_name) parts.push(entry.download_client_name)
  else if (entry.indexer_name) parts.push(entry.indexer_name)
  return parts.join(' · ')
}

function upcomingDateBadge(dateStr: string): { label: string; cls: string } {
  const today = new Date()
  const todayIso = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`
  const tmrw = new Date(today)
  tmrw.setDate(today.getDate() + 1)
  const tmrwIso = `${tmrw.getFullYear()}-${String(tmrw.getMonth() + 1).padStart(2, '0')}-${String(tmrw.getDate()).padStart(2, '0')}`

  if (dateStr === todayIso) {
    return {
      label: t('dashboard.upcomingWidget.today'),
      cls: 'border-emerald-500/40 bg-emerald-500/15 text-emerald-700 dark:text-emerald-300',
    }
  }
  if (dateStr === tmrwIso) {
    return {
      label: t('dashboard.upcomingWidget.tomorrow'),
      cls: 'border-primary/40 bg-primary/15 text-primary',
    }
  }
  const parsed = new Date(`${dateStr}T12:00:00`)
  const label = Number.isNaN(parsed.getTime())
    ? dateStr
    : parsed.toLocaleDateString(locale.value || undefined, { weekday: 'short', month: 'short', day: 'numeric' })
  return {
    label,
    cls: 'border-border bg-muted/60 text-muted-foreground',
  }
}

function formatCalendarEventSubtitle(ev: CalendarEventItem): string {
  if (ev.kind === 'episode' && ev.season_number != null && ev.episode_number != null) {
    const code = `S${String(ev.season_number).padStart(2, '0')}E${String(ev.episode_number).padStart(2, '0')}`
    const parts = [code]
    if (ev.episode_title) parts.push(ev.episode_title)
    if (ev.network_name) parts.push(ev.network_name)
    return parts.join(' · ')
  }
  return ev.release_kind.replace(/_/g, ' ')
}

const upcomingCalendarItems = computed(() => calendarEvents.value.slice(0, 8))

const libraryStorageRows = computed(() => {
  const total = Math.max(1, totalStorageBytes.value)
  const storageById = new Map((overview.value?.storage_libraries ?? []).map((s) => [s.id, s]))
  if (libraries.value.length > 0) {
    return libraries.value.map((lib) => {
      const s = storageById.get(lib.id)
      const bytes = s?.size_bytes ?? 0
      return {
        ...lib,
        count: s?.item_count ?? 0,
        bytes,
        pct: Math.round((bytes / total) * 100),
        disk: summarizeRootFolderSpace(lib.root_folders ?? []),
      }
    })
  }
  return (overview.value?.storage_libraries ?? []).map((s) => ({
    id: s.id,
    name: s.name,
    media_type: s.media_type,
    count: s.item_count,
    bytes: s.size_bytes,
    pct: Math.round((s.size_bytes / total) * 100),
    disk: null,
  }))
})

function applyPreset(preset: DashboardPresetId) {
  dashboard.applyPreset(preset)
}

const isDiscoverWidgetEnabled = computed(() =>
  dashboard.widgets.some((w) => w.id === 'discover' && w.enabled),
)

const activeDiscoverItems = computed<DiscoverItem[]>(() => {
  const shelf = discoverData.value?.shelves.find((s) => s.key === discoverTab.value)
  return shelf?.items ?? []
})

async function loadDiscoverShelves() {
  if (!isDiscoverWidgetEnabled.value) return
  loadingDiscover.value = true
  try {
    discoverData.value = await apiFetch<DiscoverShelvesResponse>(
      '/api/v1/discover/shelves?shelves=foryou,digital,theaters,physical,tv&limit=10',
    )
  } catch {
    // non-fatal
  } finally {
    loadingDiscover.value = false
  }
}

function openAddFromDiscover(item: DiscoverItem) {
  addModalTarget.value = {
    tmdb_id: item.tmdb_id,
    media_type: item.media_type === 'movies' ? 'movies' : 'tv',
    title: item.title,
    year: item.year,
    poster_url: item.poster_url,
    overview: item.overview,
  }
  showAddModal.value = true
}

watch(isDiscoverWidgetEnabled, (enabled) => {
  if (enabled && !discoverData.value && !loadingDiscover.value) {
    void loadDiscoverShelves()
  }
})

function widgetTitle(id: DashboardWidgetId): string {
  return t(`dashboard.widgets.${id}.title`)
}

function widgetDescription(id: DashboardWidgetId): string {
  return t(`dashboard.widgets.${id}.description`)
}

function moveEnabledWidget(id: DashboardWidgetId, delta: -1 | 1) {
  const list = dashboard.enabledWidgets
  const idx = list.findIndex((w) => w.id === id)
  if (idx === -1) return
  const target = list[idx + delta]
  if (!target) return
  dashboard.reorderById(id, target.id)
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
const canViewCalendar = computed(() => auth.hasPermission('calendar.view'))
const canManageSystem = computed(() => auth.hasPermission('system.settings'))

const firstMovieLibrary = computed(() => libraries.value.find((l) => l.media_type === 'movies') ?? null)
const firstTvLibrary = computed(() => libraries.value.find((l) => l.media_type !== 'movies') ?? null)
const runningTaskIds = ref<Record<string, boolean>>({})
let loadDashboardSeq = 0
let noticeTimer: ReturnType<typeof setTimeout> | null = null

async function onMediaAdded(created: SearchLibraryItem) {
  showAddModal.value = false
  addModalTarget.value = null
  await loadDashboard()
  if (isDiscoverWidgetEnabled.value) {
    void loadDiscoverShelves()
  }
  notice.value = t('library.addedNotice', { title: created.title })
  if (noticeTimer) clearTimeout(noticeTimer)
  noticeTimer = setTimeout(() => {
    notice.value = null
    noticeTimer = null
  }, 3000)
}

async function loadDashboard() {
  const seq = ++loadDashboardSeq
  loading.value = true
  error.value = null
  const today = new Date()
  const end = new Date(today)
  end.setDate(today.getDate() + 14)
  const fmt = (d: Date) =>
    `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`

  // Fire secondary widgets in parallel without blocking primary KPI/overview paint
  void apiFetch<LibraryInfo[]>('/api/v1/libraries')
    .then((libsRes) => {
      if (seq === loadDashboardSeq) libraries.value = libsRes
    })
    .catch(() => {
      if (seq === loadDashboardSeq) libraries.value = []
    })

  if (canViewQueue.value) {
    void apiFetch<QueueResponse>('/api/v1/downloads/queue')
      .then((queueRes) => {
        if (seq === loadDashboardSeq) queue.value = queueRes
      })
      .catch(() => {
        if (seq === loadDashboardSeq) queue.value = null
      })
  } else {
    queue.value = null
  }

  if (canManageSystem.value) {
    void apiFetch<IndexerSummary[]>('/api/v1/indexers')
      .then((idxRes) => {
        if (seq === loadDashboardSeq) indexers.value = idxRes
      })
      .catch(() => {
        if (seq === loadDashboardSeq) indexers.value = []
      })
    void apiFetch<TaskSummary[]>('/api/v1/system/tasks')
      .then((taskRes) => {
        if (seq === loadDashboardSeq) tasks.value = taskRes
      })
      .catch(() => {
        if (seq === loadDashboardSeq) tasks.value = []
      })
  } else {
    indexers.value = []
    tasks.value = []
  }

  if (canViewCalendar.value) {
    void apiFetch<{ events: CalendarEventItem[] }>(`/api/v1/calendar?start=${fmt(today)}&end=${fmt(end)}`)
      .then((calRes) => {
        if (seq === loadDashboardSeq) calendarEvents.value = calRes.events ?? []
      })
      .catch(() => {
        if (seq === loadDashboardSeq) calendarEvents.value = []
      })
  } else {
    calendarEvents.value = []
  }

  try {
    const overviewRes = await apiFetch<DashboardOverviewResponse>('/api/v1/dashboard').catch(() => null)
    if (seq !== loadDashboardSeq) return
    overview.value = overviewRes && overviewRes.kpi ? overviewRes : null
  } catch (err) {
    if (seq !== loadDashboardSeq) return
    error.value = err instanceof ApiError ? formatApiError(err, 'dashboard.loadFailed') : t('dashboard.loadFailed')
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
    error.value = err instanceof ApiError ? formatApiError(err, 'library.scanStartFailed') : t('library.scanStartFailed')
  }
}

async function runTaskNow(task: TaskSummary) {
  if (!canManageSystem.value || runningTaskIds.value[task.id]) return
  runningTaskIds.value = { ...runningTaskIds.value, [task.id]: true }
  try {
    await apiFetch(`/api/v1/system/tasks/${encodeURIComponent(task.id)}/run`, { method: 'POST' })
    notice.value = t('dashboard.taskStarted', { name: task.name })
    if (noticeTimer) clearTimeout(noticeTimer)
    noticeTimer = setTimeout(() => {
      notice.value = null
      noticeTimer = null
    }, 3000)
    tasks.value = await apiFetch<TaskSummary[]>('/api/v1/system/tasks').catch(() => tasks.value)
  } catch (err) {
    error.value = err instanceof ApiError ? formatApiError(err) : t('dashboard.taskRunFailed', { name: task.name })
  } finally {
    const next = { ...runningTaskIds.value }
    delete next[task.id]
    runningTaskIds.value = next
  }
}

let lastScanStatusSyncAt = 0

async function syncScanStatus() {
  lastScanStatusSyncAt = Date.now()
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
    if (Date.now() - lastScanStatusSyncAt > 5_000) {
      void syncScanStatus()
    }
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
      error.value = payload.error ? t('library.scanFailed', { error: payload.error }) : t('library.backgroundScanFailed')
    } catch {
      error.value = t('library.backgroundScanFailed')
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
  dashboard.init(auth.user?.preferences?.dashboard)
  loadDashboard()
  void loadDiscoverShelves()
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
  <div class="w-full space-y-6">
    <!-- Top Page Header (matches SettingsLayout standard) -->
    <div class="flex flex-col gap-3 border-b pb-4 sm:flex-row sm:items-end sm:justify-between">
      <div class="min-w-0">
        <h1 class="text-xl font-semibold tracking-tight">{{ t('dashboard.title') }}</h1>
        <p class="mt-0.5 text-sm text-muted-foreground tabular-nums">
          {{
            t('dashboard.overviewSummary', {
              libraries: t('dashboard.overviewLibraries', libraries.length),
              titles: t('dashboard.overviewTitles', totalIndexedTitles),
            })
          }}
        </p>
      </div>

      <div class="flex shrink-0 flex-wrap items-center gap-2">
        <Button
          size="sm"
          variant="outline"
          class="h-10 sm:h-8 text-xs"
          :disabled="loading"
          :aria-label="t('dashboard.refreshAria')"
          @click="loadDashboard"
        >
          <RefreshCw class="size-3.5" :class="{ 'animate-spin': loading }" />
          {{ t('common.refresh') }}
        </Button>
        <Button
          size="sm"
          :variant="customizing ? 'default' : 'outline'"
          class="h-10 sm:h-8 text-xs"
          @click="customizing = !customizing"
        >
          <SlidersHorizontal class="size-3.5" />
          {{ customizing ? t('dashboard.doneCustomizing') : t('dashboard.customize') }}
        </Button>
        <Button
          v-if="canManageLibraries"
          size="sm"
          class="h-10 sm:h-8 text-xs"
          @click="showAddModal = true"
        >
          <Plus class="size-3.5" />
          {{ t('library.addTitle') }}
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
          {{ scanning ? t('library.scanning') : t('dashboard.scanAll') }}
        </Button>
        <Button v-if="canViewQueue" as-child size="sm" variant="secondary" class="h-10 sm:h-8 text-xs">
          <RouterLink to="/queue">
            <Download class="size-3.5" />
            {{ t('dashboard.queueButton') }}
            <Badge
              v-if="activeQueueItems.length > 0"
              variant="default"
              class="ml-0.5 h-4 px-1.5 font-mono text-[10px] tabular-nums"
            >
              {{ activeQueueItems.length }}
            </Badge>
          </RouterLink>
        </Button>
      </div>
    </div>

    <!-- Dismissible Setup Checklist -->
    <Card v-if="showSetupChecklist" class="border-primary/30 bg-card/80">
      <CardHeader class="flex flex-col gap-3 space-y-0 pb-3 sm:flex-row sm:items-center sm:justify-between">
        <div class="min-w-0 space-y-1">
          <CardTitle class="flex flex-wrap items-center gap-2 text-base">
            <Sparkles class="size-4 text-primary" />
            {{ t('dashboard.checklist.title') }}
            <Badge variant="secondary" class="font-mono text-[11px] tabular-nums">
              {{ completedChecklistCount }}/{{ setupChecklistItems.length }}
            </Badge>
          </CardTitle>
          <CardDescription class="text-xs">
            {{ t('dashboard.checklist.description') }}
          </CardDescription>
        </div>
        <div class="flex shrink-0 flex-wrap items-center gap-2">
          <Button as-child size="sm" variant="outline" class="h-10 sm:h-8 text-xs">
            <RouterLink to="/setup">{{ t('dashboard.checklist.openWizard') }}</RouterLink>
          </Button>
          <Button
            size="sm"
            variant="ghost"
            class="h-10 sm:h-8 text-xs text-muted-foreground"
            :disabled="dismissingChecklist"
            @click="dismissSetupChecklist"
          >
            <X class="size-3.5" />
            {{ t('dashboard.checklist.dismiss') }}
          </Button>
        </div>
      </CardHeader>
      <CardContent>
        <div class="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
          <RouterLink
            v-for="item in setupChecklistItems"
            :key="item.id"
            :to="item.to"
            class="flex min-h-11 sm:min-h-10 items-center justify-between gap-2 rounded-md border px-3 py-2 text-xs transition-colors hover:bg-accent/50"
            :class="item.done ? 'border-emerald-500/30 bg-emerald-500/5 text-muted-foreground' : 'border-border bg-background'"
          >
            <span class="flex min-w-0 items-center gap-2 font-medium" :class="{ 'line-through': item.done }">
              <CircleCheck v-if="item.done" class="size-4 shrink-0 text-emerald-600 dark:text-emerald-400" />
              <Circle v-else class="size-4 shrink-0 text-muted-foreground" />
              <span class="truncate">{{ item.label }}</span>
            </span>
            <span class="shrink-0 text-[11px] text-primary">{{ item.done ? t('dashboard.checklist.done') : t('dashboard.checklist.setUp') }}</span>
          </RouterLink>
        </div>
      </CardContent>
    </Card>

    <!-- Customize Widgets Panel -->
    <Card v-if="customizing" class="border-primary/40 bg-card/80">
      <CardHeader class="flex flex-col gap-3 space-y-0 pb-3 sm:flex-row sm:items-start sm:justify-between">
        <div class="min-w-0 space-y-1">
          <CardTitle class="text-sm">{{ t('dashboard.customizePanel.title') }}</CardTitle>
          <CardDescription class="text-xs">
            {{ t('dashboard.customizePanel.description') }}
          </CardDescription>
        </div>
        <div class="flex shrink-0 items-center gap-2">
          <Button size="sm" variant="outline" class="h-10 sm:h-8 text-xs" @click="dashboard.resetDefaults()">
            <RotateCcw class="size-3.5" />
            {{ t('common.resetDefaults') }}
          </Button>
          <Button
            size="icon"
            variant="ghost"
            class="size-10 sm:size-8"
            :aria-label="t('dashboard.customizePanel.closeAria')"
            @click="customizing = false"
          >
            <X class="size-4" />
          </Button>
        </div>
      </CardHeader>
      <CardContent class="space-y-3">
        <div class="flex flex-wrap items-center gap-2 border-b pb-3 text-xs">
          <span class="font-medium text-muted-foreground">{{ t('dashboard.customizePanel.presetsLabel') }}</span>
          <Button size="sm" variant="outline" class="h-9 sm:h-7 text-xs" @click="applyPreset('focused')">
            {{ t('dashboard.customizePanel.presetFocused') }}
          </Button>
          <Button size="sm" variant="outline" class="h-9 sm:h-7 text-xs" @click="applyPreset('balanced')">
            {{ t('dashboard.customizePanel.presetBalanced') }}
          </Button>
          <Button size="sm" variant="outline" class="h-9 sm:h-7 text-xs" @click="applyPreset('discover')">
            {{ t('dashboard.customizePanel.presetDiscover') }}
          </Button>
          <Button size="sm" variant="outline" class="h-9 sm:h-7 text-xs" @click="applyPreset('complete')">
            {{ t('dashboard.customizePanel.presetComplete') }}
          </Button>
        </div>
        <div class="grid grid-cols-1 gap-2 sm:grid-cols-2 xl:grid-cols-4">
          <label
            v-for="w in dashboard.widgets"
            :key="w.id"
            class="flex min-h-11 cursor-pointer items-start gap-2.5 rounded-md border p-2.5 text-xs transition-colors"
            :class="w.enabled ? 'border-primary/60 bg-accent/50' : 'bg-background/40 hover:bg-accent/30'"
          >
            <input
              type="checkbox"
              :checked="w.enabled"
              class="mt-0.5 size-4 shrink-0 accent-primary"
              @change="dashboard.toggleWidget(w.id)"
            />
            <div class="min-w-0">
              <p class="font-medium">{{ widgetTitle(w.id) }}</p>
              <p class="text-[11px] text-muted-foreground">{{ widgetDescription(w.id) }}</p>
            </div>
          </label>
        </div>
      </CardContent>
    </Card>

    <!-- Live Scan Progress Banner -->
    <div v-if="scanning" class="space-y-2 rounded-lg border bg-card p-3.5 text-xs">
      <div class="flex items-center justify-between gap-2">
        <span class="min-w-0 truncate font-medium">
          {{ t('library.scanningBanner', { name: scanProgress?.library_name ?? t('nav.libraries') }) }}
          <span v-if="scanProgress?.current_title" class="text-muted-foreground">
            — {{ scanProgress.current_title }}
          </span>
        </span>
        <span v-if="scanProgress && scanProgress.total > 0" class="shrink-0 font-mono tabular-nums text-muted-foreground">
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

    <!-- Status Banners (matches Settings standard) -->
    <div
      v-if="error"
      role="alert"
      class="flex items-start justify-between gap-3 rounded-lg border border-destructive/40 bg-destructive/10 px-4 py-2.5 text-sm text-destructive"
    >
      <span class="min-w-0 break-words">{{ error }}</span>
      <button
        type="button"
        class="shrink-0 cursor-pointer rounded p-1 text-destructive/80 hover:bg-destructive/15 hover:text-destructive"
        :aria-label="t('common.dismissError')"
        @click="error = null"
      >
        <X class="size-4" />
      </button>
    </div>

    <div
      v-if="notice"
      role="status"
      class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-400"
    >
      {{ notice }}
    </div>

    <!-- Initial Skeleton Loading State -->
    <div
      v-if="loading && !overview && libraries.length === 0"
      aria-busy="true"
      class="space-y-5"
    >
      <span class="sr-only">{{ t('dashboard.loadingDashboard') }}</span>
      <div class="grid grid-cols-2 gap-3 sm:grid-cols-3 xl:grid-cols-5">
        <Card v-for="n in 5" :key="n" class="p-3.5" :class="n === 5 ? 'col-span-2 sm:col-span-1' : ''">
          <div class="h-3.5 w-20 animate-pulse rounded bg-muted" />
          <div class="mt-2.5 h-6 w-14 animate-pulse rounded bg-muted" />
          <div class="mt-2 h-3 w-28 animate-pulse rounded bg-muted" />
        </Card>
      </div>
      <Card>
        <CardHeader class="pb-3">
          <div class="h-4 w-32 animate-pulse rounded bg-muted" />
        </CardHeader>
        <CardContent>
          <div class="flex gap-3 overflow-hidden">
            <div v-for="n in 6" :key="n" class="w-28 shrink-0 space-y-2 sm:w-32 md:w-36">
              <div class="aspect-[2/3] w-full animate-pulse rounded-md bg-muted" />
              <div class="h-3 w-20 animate-pulse rounded bg-muted" />
            </div>
          </div>
        </CardContent>
      </Card>
      <div class="grid grid-cols-1 gap-5 xl:grid-cols-2">
        <Card v-for="n in 2" :key="n">
          <CardHeader class="pb-3">
            <div class="h-4 w-36 animate-pulse rounded bg-muted" />
          </CardHeader>
          <CardContent class="space-y-2.5">
            <div v-for="r in 3" :key="r" class="h-10 w-full animate-pulse rounded-md bg-muted" />
          </CardContent>
        </Card>
      </div>
    </div>

    <!-- Empty Dashboard State (if user turned off all widgets) -->
    <div
      v-else-if="dashboard.enabledWidgets.length === 0"
      class="flex min-h-[35dvh] flex-col items-center justify-center rounded-lg border border-dashed p-10 text-center"
    >
      <p class="text-sm font-medium">{{ t('dashboard.customizePanel.emptyTitle') }}</p>
      <p class="mt-1 text-xs text-muted-foreground">{{ t('dashboard.customizePanel.emptyDescription') }}</p>
      <Button size="sm" class="mt-3 h-10 sm:h-8" @click="customizing = true">{{ t('dashboard.customizePanel.title') }}</Button>
    </div>

    <!-- Modular 2-Column Draggable Widget Grid -->
    <div v-else class="grid grid-cols-1 gap-5 xl:grid-cols-2">
      <div
        v-for="(w, widgetIdx) in dashboard.enabledWidgets"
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
          <div class="flex min-w-0 items-center gap-1.5 font-medium">
            <GripVertical class="size-3.5 shrink-0 cursor-grab text-muted-foreground" />
            <span class="truncate">{{ widgetTitle(w.id) }}</span>
          </div>
          <div class="flex shrink-0 items-center gap-1">
            <button
              type="button"
              class="hidden xl:inline-flex h-7 cursor-pointer items-center gap-1 rounded border border-border/80 bg-background/70 px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
              :aria-label="w.width === 'full' ? t('dashboard.customizePanel.switchHalfAria', { title: widgetTitle(w.id) }) : t('dashboard.customizePanel.switchFullAria', { title: widgetTitle(w.id) })"
              @click="dashboard.setWidgetWidth(w.id, w.width === 'full' ? 'half' : 'full')"
            >
              <Columns2 v-if="w.width === 'full'" class="size-3" />
              <Square v-else class="size-3" />
              <span>{{ w.width === 'full' ? t('dashboard.customizePanel.half') : t('dashboard.customizePanel.full') }}</span>
            </button>
            <button
              type="button"
              class="flex size-10 sm:size-7 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
              :disabled="widgetIdx === 0"
              :aria-label="t('dashboard.customizePanel.moveEarlierAria', { title: widgetTitle(w.id) })"
              @click="moveEnabledWidget(w.id, -1)"
            >
              <ArrowUp class="size-3.5" />
            </button>
            <button
              type="button"
              class="flex size-10 sm:size-7 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground disabled:cursor-not-allowed disabled:opacity-40"
              :disabled="widgetIdx === dashboard.enabledWidgets.length - 1"
              :aria-label="t('dashboard.customizePanel.moveLaterAria', { title: widgetTitle(w.id) })"
              @click="moveEnabledWidget(w.id, 1)"
            >
              <ArrowDown class="size-3.5" />
            </button>
            <button
              type="button"
              class="flex size-10 sm:size-7 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-destructive"
              :aria-label="t('dashboard.customizePanel.hideAria', { title: widgetTitle(w.id) })"
              @click="dashboard.toggleWidget(w.id)"
            >
              <X class="size-3.5" />
            </button>
          </div>
        </div>

        <!-- WIDGET: KPI SUMMARY STRIP -->
        <div v-if="w.id === 'kpi'" class="grid grid-cols-2 gap-3 sm:grid-cols-3 xl:grid-cols-5">
          <component
            :is="firstMovieLibrary ? RouterLink : 'div'"
            :to="firstMovieLibrary ? `/library/${firstMovieLibrary.id}` : undefined"
            class="block min-w-0"
          >
            <Card
              class="h-full p-3.5 transition-colors"
              :class="firstMovieLibrary ? 'hover:border-primary/50' : ''"
            >
              <div class="flex items-center justify-between gap-2 text-xs text-muted-foreground">
                <span class="flex min-w-0 items-center gap-1.5">
                  <Film class="size-3.5 shrink-0" />
                  <span class="truncate">{{ t('common.movies') }}</span>
                </span>
                <span v-if="movieTotalCount > 0" class="shrink-0 font-mono tabular-nums text-emerald-700 dark:text-emerald-400">
                  {{ Math.round((movieOnDiskCount / movieTotalCount) * 100) }}%
                </span>
              </div>
              <div class="mt-1.5 font-mono text-xl font-bold tabular-nums">{{ movieTotalCount }}</div>
              <p class="mt-1 truncate text-xs tabular-nums text-muted-foreground">
                {{ t('dashboard.kpi.moviesSummary', { missing: movieMissingCount, upgrades: upgradesTotal }) }}
              </p>
            </Card>
          </component>

          <component
            :is="firstTvLibrary ? RouterLink : 'div'"
            :to="firstTvLibrary ? `/library/${firstTvLibrary.id}` : undefined"
            class="block min-w-0"
          >
            <Card
              class="h-full p-3.5 transition-colors"
              :class="firstTvLibrary ? 'hover:border-primary/50' : ''"
            >
              <div class="flex items-center justify-between gap-2 text-xs text-muted-foreground">
                <span class="flex min-w-0 items-center gap-1.5">
                  <Tv class="size-3.5 shrink-0" />
                  <span class="truncate">{{ t('dashboard.kpi.tvAndAnime') }}</span>
                </span>
                <span v-if="tvTotalEps > 0" class="shrink-0 font-mono tabular-nums text-emerald-700 dark:text-emerald-400">
                  {{ Math.round((tvAvailEps / tvTotalEps) * 100) }}%
                </span>
              </div>
              <div class="mt-1.5 font-mono text-xl font-bold tabular-nums">{{ tvShowsCount }}</div>
              <p class="mt-1 truncate text-xs tabular-nums text-muted-foreground">
                {{ t('dashboard.kpi.tvEpisodesSummary', { available: tvAvailEps, total: tvTotalEps }) }}
              </p>
            </Card>
          </component>

          <component
            :is="canViewQueue ? RouterLink : 'div'"
            :to="canViewQueue ? '/queue' : undefined"
            class="block min-w-0"
          >
            <Card
              class="h-full p-3.5 transition-colors"
              :class="canViewQueue ? 'hover:border-primary/50' : ''"
            >
              <div class="flex items-center justify-between gap-2 text-xs text-muted-foreground">
                <span class="flex min-w-0 items-center gap-1.5">
                  <Download class="size-3.5 shrink-0" />
                  <span class="truncate">{{ t('dashboard.kpi.activeQueue') }}</span>
                </span>
                <span v-if="canViewQueue && activeQueueItems.length > 0" class="shrink-0 font-mono text-emerald-700 dark:text-emerald-400">
                  {{ t('dashboard.kpi.live') }}
                </span>
              </div>
              <div class="mt-1.5 font-mono text-xl font-bold tabular-nums">
                {{ canViewQueue ? activeQueueItems.length : '—' }}
                <span v-if="canViewQueue && totalSpeedBps > 0" class="text-xs font-normal text-muted-foreground">
                  {{ formatBytes(totalSpeedBps) }}/s
                </span>
              </div>
              <p class="mt-1 truncate text-xs tabular-nums text-muted-foreground">
                <template v-if="canViewQueue">
                  {{ t('dashboard.kpi.connectedClients', (queue?.clients ?? []).length) }}
                </template>
                <template v-else>{{ t('dashboard.kpi.queueRestricted') }}</template>
              </p>
            </Card>
          </component>

          <Card class="h-full min-w-0 p-3.5">
            <div class="flex items-center justify-between gap-2 text-xs text-muted-foreground">
              <span class="flex min-w-0 items-center gap-1.5">
                <HardDrive class="size-3.5 shrink-0" />
                <span class="truncate">{{ t('dashboard.kpi.storage') }}</span>
              </span>
              <span
                v-if="diskSummary"
                class="shrink-0 font-mono tabular-nums"
                :class="diskUsageTextClass(diskSummary.usedPct)"
              >
                {{ t('dashboard.kpi.usedPct', { pct: diskSummary.usedPct }) }}
              </span>
              <span v-else class="shrink-0 font-mono tabular-nums">{{ t('dashboard.kpi.libsShort', { count: libraries.length }) }}</span>
            </div>
            <div class="mt-1.5 font-mono text-xl font-bold tabular-nums">{{ formatBytes(totalStorageBytes) }}</div>
            <div v-if="diskSummary" class="mt-1.5 h-1.5 w-full overflow-hidden rounded-full bg-muted">
              <div
                class="h-full transition-all"
                :class="diskUsageBarClass(diskSummary.usedPct)"
                :style="{ width: `${diskSummary.usedPct}%` }"
              />
            </div>
            <p class="mt-1 truncate text-xs tabular-nums text-muted-foreground">
              <template v-if="diskSummary">
                {{ t('dashboard.kpi.freeAndTotal', { free: formatBytes(diskSummary.freeBytes), total: formatBytes(diskSummary.totalBytes) }) }}
              </template>
              <template v-else>{{ t('dashboard.kpi.indexedOnDisk') }}</template>
            </p>
          </Card>

          <component
            :is="canManageSystem || unmatchedTotalCount > 0 ? RouterLink : 'div'"
            :to="canManageSystem || unmatchedTotalCount > 0 ? healthCardTarget : undefined"
            class="col-span-2 block min-w-0 sm:col-span-1"
          >
            <Card
              class="h-full p-3.5 transition-colors"
              :class="canManageSystem || unmatchedTotalCount > 0 ? 'hover:border-primary/50' : ''"
            >
              <div class="flex items-center justify-between gap-2 text-xs text-muted-foreground">
                <span>{{ t('dashboard.kpi.health') }}</span>
                <span
                  class="shrink-0 font-mono tabular-nums"
                  :class="totalWarnings > 0 || unmatchedTotalCount > 0 ? 'text-amber-700 dark:text-amber-400' : 'text-emerald-700 dark:text-emerald-400'"
                >
                  {{
                    totalWarnings > 0
                      ? t('dashboard.kpi.warnCount', { count: totalWarnings })
                      : unmatchedTotalCount > 0
                        ? t('dashboard.kpi.unmatchedShort', { count: unmatchedTotalCount })
                        : t('dashboard.kpi.ok')
                  }}
                </span>
              </div>
              <div class="mt-1.5 text-xl font-bold">
                {{
                  totalWarnings > 0
                    ? t('dashboard.kpi.attention')
                    : unmatchedTotalCount > 0
                      ? t('dashboard.kpi.unmatchedHeading', { count: unmatchedTotalCount })
                      : t('dashboard.kpi.healthy')
                }}
              </div>
              <p
                class="mt-1 truncate text-xs"
                :class="totalWarnings > 0 || unmatchedTotalCount > 0 ? 'text-amber-700 dark:text-amber-400' : 'text-muted-foreground'"
              >
                <template v-if="healthWarnings[0]">
                  {{ healthWarnings[0].source }}: {{ healthWarnings[0].message }}
                </template>
                <template v-else-if="unmatchedTotalCount > 0">
                  {{ t('dashboard.triage.reviewUnmatched') }}
                </template>
                <template v-else-if="canManageSystem">
                  {{ t('dashboard.kpi.activeIndexers', { count: overview?.services.indexers_enabled ?? indexers.filter((i) => i.enabled).length }) }}
                </template>
                <template v-else>{{ t('dashboard.kpi.servicesOnline') }}</template>
              </p>
            </Card>
          </component>
        </div>

        <!-- WIDGET: DISCOVER RAIL -->
        <Card v-else-if="w.id === 'discover'">
          <CardHeader class="flex flex-col gap-2.5 space-y-0 pb-3 sm:flex-row sm:flex-wrap sm:items-center sm:justify-between">
            <div class="flex flex-wrap items-center gap-2">
              <CardTitle class="flex items-center gap-1.5 text-sm">
                <Sparkles class="size-4 text-primary" />
                {{ t('dashboard.widgets.discover.title') }}
              </CardTitle>
              <Badge
                v-if="discoverData?.plex_synced"
                variant="outline"
                class="border-amber-500/40 bg-amber-500/10 text-[10px] text-amber-700 dark:text-amber-300"
              >
                {{ t('discover.plexSynced') }}
              </Badge>
            </div>
            <div class="flex flex-wrap items-center gap-2">
              <div class="scrollbar-none max-w-full overflow-x-auto">
                <div
                  role="tablist"
                  :aria-label="t('discover.title')"
                  class="flex w-max items-center rounded-md border bg-background p-0.5 text-xs whitespace-nowrap"
                >
                  <button
                    v-for="tab in ([
                      { id: 'foryou', label: t('discover.shelves.foryouShort') },
                      { id: 'digital', label: t('discover.shelves.digitalShort') },
                      { id: 'theaters', label: t('discover.shelves.theatersShort') },
                      { id: 'physical', label: t('discover.shelves.physicalShort') },
                      { id: 'tv', label: t('discover.shelves.tvShort') },
                    ] as const)"
                    :key="tab.id"
                    type="button"
                    role="tab"
                    :aria-selected="discoverTab === tab.id"
                    class="min-h-10 sm:min-h-7 cursor-pointer rounded px-2.5 py-1 transition-colors"
                    :class="discoverTab === tab.id ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
                    @click="discoverTab = tab.id"
                  >
                    {{ tab.label }}
                  </button>
                </div>
              </div>
              <RouterLink
                to="/discover"
                class="text-xs font-medium text-muted-foreground transition-colors hover:text-foreground"
              >
                {{ t('discover.browseAll') }}
              </RouterLink>
            </div>
          </CardHeader>
          <CardContent>
            <div v-if="loadingDiscover" class="py-6 text-center text-xs text-muted-foreground">
              {{ t('common.loading') }}
            </div>
            <div
              v-else-if="discoverData && !discoverData.tmdb_configured"
              class="py-6 text-center text-xs text-muted-foreground"
            >
              {{ t('discover.tmdbRequired') }}
            </div>
            <div v-else-if="activeDiscoverItems.length === 0" class="py-6 text-center text-xs text-muted-foreground">
              {{ t('discover.emptyShelf') }}
            </div>
            <div v-else class="scrollbar-none flex snap-x snap-mandatory gap-3 overflow-x-auto pb-1">
              <div
                v-for="item in activeDiscoverItems"
                :key="`${item.media_type}:${item.tmdb_id}`"
                class="group w-28 shrink-0 snap-start overflow-hidden rounded-md border bg-background transition-colors hover:border-primary/60 sm:w-32 md:w-36"
              >
                <component
                  :is="item.in_library && item.media_item_id ? RouterLink : 'button'"
                  :to="item.in_library && item.media_item_id ? `/media/${item.media_item_id}` : undefined"
                  :type="item.in_library && item.media_item_id ? undefined : 'button'"
                  class="block w-full text-left cursor-pointer"
                  @click="!item.in_library && canManageLibraries ? openAddFromDiscover(item) : undefined"
                >
                  <div class="relative aspect-[2/3] w-full bg-muted">
                    <img
                      v-if="item.poster_url"
                      :src="posterThumbUrl(item.poster_url)"
                      :alt="item.title"
                      class="h-full w-full object-cover transition-transform duration-300 group-hover:scale-105"
                      loading="lazy"
                      decoding="async"
                    />
                    <div v-else class="flex h-full items-center justify-center p-2 text-center text-[11px] text-muted-foreground">
                      {{ item.title }}
                    </div>
                    <div class="absolute left-1.5 top-1.5">
                      <Badge
                        v-if="item.has_file"
                        class="bg-emerald-600/90 px-1.5 py-0 text-[10px] text-white"
                      >
                        {{ t('discover.statusOnDisk') }}
                      </Badge>
                      <Badge
                        v-else-if="item.in_library"
                        class="bg-amber-500/90 px-1.5 py-0 text-[10px] text-amber-950"
                      >
                        {{ t('discover.statusWanted') }}
                      </Badge>
                      <Badge
                        v-else-if="canManageLibraries"
                        class="bg-primary/90 px-1.5 py-0 text-[10px] text-primary-foreground"
                      >
                        {{ t('discover.statusAdd') }}
                      </Badge>
                    </div>
                    <Badge
                      v-if="item.vote_average"
                      variant="secondary"
                      class="absolute right-1.5 top-1.5 bg-background/85 px-1.5 py-0 text-[10px] tabular-nums backdrop-blur-xs"
                    >
                      ★ {{ item.vote_average.toFixed(1) }}
                    </Badge>
                  </div>
                  <div class="p-2">
                    <p class="truncate text-xs font-medium">{{ item.title }}</p>
                    <p class="mt-0.5 truncate text-[11px] text-muted-foreground">
                      {{ item.reason || item.year || '—' }}
                    </p>
                  </div>
                </component>
              </div>
            </div>
          </CardContent>
        </Card>

        <!-- WIDGET: RECENTLY ADDED SHELF -->
        <Card v-else-if="w.id === 'recent'">
          <CardHeader class="flex flex-col gap-2.5 space-y-0 pb-3 sm:flex-row sm:flex-wrap sm:items-center sm:justify-between">
            <div class="flex flex-wrap items-center gap-2.5 sm:gap-3">
              <CardTitle class="text-sm">{{ t('dashboard.widgets.recent.title') }}</CardTitle>
              <div
                role="tablist"
                :aria-label="t('dashboard.recent.filterAria')"
                class="flex items-center rounded-md border bg-background p-0.5 text-xs"
              >
                <button
                  v-for="tab in ([
                    { value: 'all', label: t('common.all') },
                    { value: 'movies', label: t('common.movies') },
                    { value: 'tv', label: t('dashboard.recent.tabTv') },
                  ] as const)"
                  :key="tab.value"
                  type="button"
                  role="tab"
                  :aria-selected="recentTab === tab.value"
                  class="min-h-10 sm:min-h-7 cursor-pointer rounded px-2.5 transition-colors sm:px-2"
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
                  :aria-label="t('dashboard.recent.scrollLeftAria')"
                  @click="scrollRecentShelf(-1)"
                >
                  <ChevronLeft class="size-4" />
                </Button>
                <Button
                  size="icon"
                  variant="outline"
                  class="size-7"
                  :disabled="!canScrollRecentRight"
                  :aria-label="t('dashboard.recent.scrollRightAria')"
                  @click="scrollRecentShelf(1)"
                >
                  <ChevronRight class="size-4" />
                </Button>
              </div>
              <RouterLink
                v-if="libraries[0]"
                :to="`/library/${libraries[0].id}`"
                class="text-xs font-medium text-muted-foreground transition-colors hover:text-foreground"
              >
                {{ t('dashboard.recent.browseLibraries') }}
              </RouterLink>
            </div>
          </CardHeader>
          <CardContent>
            <div v-if="recentlyAdded.length === 0" class="flex flex-col items-center gap-2 py-6 text-center text-xs text-muted-foreground">
              <template v-if="totalIndexedTitles === 0">
                <p>{{ t('dashboard.recent.emptyNoMedia') }}</p>
                <Button v-if="canManageLibraries" as-child size="sm" variant="outline" class="h-10 sm:h-8 text-xs">
                  <RouterLink to="/settings/libraries">{{ t('library.configureLibraries') }}</RouterLink>
                </Button>
              </template>
              <template v-else>
                <p>{{ recentTab === 'movies' ? t('dashboard.recent.emptyNoMovies') : t('dashboard.recent.emptyNoTv') }}</p>
                <Button size="sm" variant="ghost" class="h-10 sm:h-8 text-xs" @click="recentTab = 'all'">
                  {{ t('dashboard.recent.showAllMedia') }}
                </Button>
              </template>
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
                      :src="posterThumbUrl(item.poster_url)"
                      :alt="item.title"
                      class="h-full w-full object-cover transition-transform duration-300 group-hover:scale-105"
                      loading="lazy"
                      decoding="async"
                    />
                    <div v-else class="flex h-full items-center justify-center p-2 text-center text-[11px] text-muted-foreground">
                      {{ item.title }}
                    </div>
                    <div class="absolute right-1.5 top-1.5 flex flex-col items-end gap-1">
                      <Badge v-if="item.quality_badge" variant="secondary" class="bg-background/85 px-1.5 py-0 text-[10px] backdrop-blur-xs">
                        {{ item.quality_badge }}
                      </Badge>
                    </div>
                  </div>
                  <div class="p-2">
                    <p class="truncate text-xs font-medium">{{ item.title }}</p>
                    <p class="mt-0.5 truncate text-[11px] text-muted-foreground">
                      {{ item.year || '—' }} · {{ item.created_at ? formatRelativeTime(item.created_at, Date.now(), locale) : '—' }}
                    </p>
                  </div>
                </RouterLink>
              </div>
            </div>
          </CardContent>
        </Card>

        <!-- WIDGET: OVERNIGHT ACTIVITY -->
        <Card v-else-if="w.id === 'overnight'">
          <CardHeader class="flex flex-col gap-2 space-y-0 pb-3 sm:flex-row sm:items-center sm:justify-between">
            <CardTitle class="text-sm">{{ t('dashboard.widgets.overnight.title') }}</CardTitle>
            <RouterLink
              v-if="canViewQueue"
              to="/queue"
              class="text-xs font-medium text-muted-foreground transition-colors hover:text-foreground"
            >
              {{ t('dashboard.overnightWidget.historyLink') }}
            </RouterLink>
          </CardHeader>
          <CardContent class="space-y-1.5 text-xs">
            <div v-if="overnightActivity.length === 0" class="py-6 text-center text-muted-foreground">
              {{ t('dashboard.overnightWidget.empty') }}
            </div>
            <component
              :is="entry.media_item_id ? RouterLink : 'div'"
              v-for="entry in overnightActivity"
              :key="entry.id"
              :to="entry.media_item_id ? `/media/${entry.media_item_id}` : undefined"
              class="flex min-h-11 sm:min-h-10 items-center justify-between gap-2.5 rounded-md px-2.5 py-2 transition-colors"
              :class="entry.media_item_id ? 'hover:bg-accent/50' : ''"
            >
              <div class="flex min-w-0 items-center gap-2.5">
                <span class="size-2 shrink-0 rounded-full" :class="activityDotClass(entry.event_type)" />
                <div class="min-w-0">
                  <p class="truncate font-medium">{{ entry.source_title }}</p>
                  <p class="truncate text-[11px] text-muted-foreground">
                    {{ activitySummary(entry) }}
                  </p>
                </div>
              </div>
              <span class="shrink-0 text-[11px] tabular-nums text-muted-foreground">
                {{ formatRelativeTime(entry.created_at, Date.now(), locale) }}
              </span>
            </component>
          </CardContent>
        </Card>

        <!-- WIDGET: ACTIVE DOWNLOADS & QUEUE -->
        <Card v-else-if="w.id === 'queue'">
          <CardHeader class="flex flex-col gap-2 space-y-0 pb-3 sm:flex-row sm:items-center sm:justify-between">
            <div class="flex items-center gap-2">
              <CardTitle class="text-sm">{{ t('dashboard.widgets.queue.title') }}</CardTitle>
              <Badge v-if="canViewQueue" variant="secondary" class="font-mono text-[11px] tabular-nums">
                {{ activeQueueItems.length }}
              </Badge>
            </div>
            <RouterLink
              v-if="canViewQueue"
              to="/queue"
              class="text-xs font-medium text-muted-foreground transition-colors hover:text-foreground"
            >
              {{ t('dashboard.queueWidget.openFullQueue') }}
            </RouterLink>
          </CardHeader>
          <CardContent class="space-y-2.5 text-xs">
            <div v-if="!canViewQueue" class="py-4 text-center text-muted-foreground">
              {{ t('dashboard.queueWidget.requiresPermission') }}
            </div>
            <div v-else-if="activeQueueItems.length === 0" class="py-4 text-center text-muted-foreground">
              {{ t('dashboard.queueWidget.noActiveDownloads') }}
            </div>
            <template v-else>
              <div
                v-for="item in activeQueueItems.slice(0, 5)"
                :key="`${item.client_id}:${item.external_id}`"
                class="space-y-1.5 rounded-md border bg-background/50 p-2.5"
              >
                <div class="flex items-center justify-between gap-2">
                  <span class="min-w-0 truncate font-medium">{{ item.title }}</span>
                  <span class="shrink-0 font-mono text-[11px] tabular-nums text-muted-foreground">
                    {{ Math.round(item.progress_pct) }}%
                  </span>
                </div>
                <div class="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                  <div class="h-full bg-primary transition-all" :style="{ width: `${Math.min(100, item.progress_pct)}%` }" />
                </div>
                <div class="flex items-center justify-between gap-2 text-[11px] text-muted-foreground">
                  <span class="min-w-0 truncate">{{ item.client_name }} · {{ item.status }}</span>
                  <span class="shrink-0 font-mono tabular-nums">{{ formatBytes(item.download_speed_bps) }}/s</span>
                </div>
              </div>
              <div v-if="activeQueueItems.length > 5" class="pt-1 text-right text-[11px] text-muted-foreground">
                <RouterLink to="/queue" class="hover:text-foreground hover:underline">
                  {{ t('dashboard.queueWidget.showingOf', { shown: 5, total: activeQueueItems.length }) }}
                </RouterLink>
              </div>
            </template>
          </CardContent>
        </Card>

        <!-- WIDGET: NEEDS ATTENTION (TRIAGE) -->
        <Card v-else-if="w.id === 'triage'">
          <CardHeader class="flex flex-col gap-2.5 space-y-0 pb-3 sm:flex-row sm:flex-wrap sm:items-center sm:justify-between">
            <CardTitle class="text-sm">{{ t('dashboard.widgets.triage.title') }}</CardTitle>
            <div class="scrollbar-none max-w-full overflow-x-auto">
              <div
                role="tablist"
                :aria-label="t('dashboard.triage.categoriesAria')"
                class="flex w-max items-center rounded-md border bg-background p-0.5 text-xs whitespace-nowrap"
              >
                <button
                  type="button"
                  role="tab"
                  :aria-selected="triageTab === 'missing'"
                  class="min-h-10 sm:min-h-7 cursor-pointer rounded px-2.5 py-1 tabular-nums transition-colors"
                  :class="triageTab === 'missing' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
                  @click="triageTab = 'missing'"
                >
                  {{ t('dashboard.triage.tabMissing', { count: missingTotal }) }}
                </button>
                <button
                  type="button"
                  role="tab"
                  :aria-selected="triageTab === 'upgrades'"
                  class="min-h-10 sm:min-h-7 cursor-pointer rounded px-2.5 py-1 tabular-nums transition-colors"
                  :class="triageTab === 'upgrades' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
                  @click="triageTab = 'upgrades'"
                >
                  {{ t('dashboard.triage.tabUpgrades', { count: upgradesTotal }) }}
                </button>
                <button
                  type="button"
                  role="tab"
                  :aria-selected="triageTab === 'unmatched'"
                  class="min-h-10 sm:min-h-7 cursor-pointer rounded px-2.5 py-1 tabular-nums transition-colors"
                  :class="triageTab === 'unmatched' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
                  @click="triageTab = 'unmatched'"
                >
                  {{ t('dashboard.triage.tabUnmatched', { count: unmatchedItemsTotal }) }}
                </button>
              </div>
            </div>
          </CardHeader>
          <CardContent class="space-y-1 text-xs">
            <div
              v-if="activeTriageItems.length === 0"
              class="py-6 text-center text-muted-foreground"
            >
              {{ t('dashboard.triage.empty') }}
            </div>
            <template v-else>
              <RouterLink
                v-for="item in activeTriageItems"
                :key="item.id"
                :to="`/media/${item.id}`"
                class="flex min-h-11 sm:min-h-10 items-center justify-between gap-3 rounded-md px-2.5 py-2 transition-colors hover:bg-accent/50"
              >
                <div class="min-w-0">
                  <p class="truncate font-medium">
                    {{ item.title }} <span v-if="item.year" class="text-muted-foreground">({{ item.year }})</span>
                  </p>
                  <p class="truncate text-[11px] text-muted-foreground">
                    {{ item.subtitle }}
                  </p>
                </div>
                <Badge variant="outline" class="shrink-0 text-[10px]">{{ t('dashboard.triage.inspect') }}</Badge>
              </RouterLink>
              <div
                v-if="triageTab === 'unmatched' && unmatchedItemsTotal > 0"
                class="flex items-center justify-between pt-2 text-[11px] text-muted-foreground tabular-nums"
              >
                <span>{{ t('dashboard.triage.showingOf', { shown: activeTriageItems.length, total: activeTriageTotal }) }}</span>
                <RouterLink
                  to="/unmatched"
                  class="font-medium text-amber-700 hover:underline dark:text-amber-300"
                >
                  {{ t('dashboard.triage.reviewUnmatched') }}
                </RouterLink>
              </div>
              <div
                v-else-if="activeTriageTotal > activeTriageItems.length"
                class="flex items-center justify-between pt-2 text-[11px] text-muted-foreground tabular-nums"
              >
                <span>{{ t('dashboard.triage.showingOf', { shown: activeTriageItems.length, total: activeTriageTotal }) }}</span>
                <RouterLink
                  v-if="libraries[0]"
                  :to="`/library/${libraries[0].id}`"
                  class="font-medium hover:text-foreground hover:underline"
                >
                  {{ t('dashboard.triage.viewLibrary') }}
                </RouterLink>
              </div>
            </template>
          </CardContent>
        </Card>

        <!-- WIDGET: STORAGE & LIBRARIES -->
        <Card v-else-if="w.id === 'storage'">
          <CardHeader class="flex flex-col gap-2 space-y-0 pb-3 sm:flex-row sm:items-center sm:justify-between">
            <CardTitle class="text-sm">{{ t('dashboard.widgets.storage.title') }}</CardTitle>
            <span class="font-mono text-xs tabular-nums text-muted-foreground">
              {{ formatBytes(totalStorageBytes) }}
              <template v-if="diskSummary"> · {{ t('dashboard.storageWidget.freeSuffix', { free: formatBytes(diskSummary.freeBytes) }) }}</template>
            </span>
          </CardHeader>
          <CardContent class="space-y-3 text-xs">
            <div
              v-if="diskSummary"
              class="space-y-1.5 rounded-md border bg-background/50 p-2.5"
            >
              <div class="flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5">
                <span class="font-medium">
                  {{ t('dashboard.storageWidget.diskSpace') }}
                  <span v-if="diskSummary.volumeCount > 1" class="font-normal text-muted-foreground">
                    {{ t('dashboard.storageWidget.volumesCount', { count: diskSummary.volumeCount }) }}
                  </span>
                </span>
                <span class="font-mono tabular-nums text-muted-foreground">
                  <span :class="diskUsageTextClass(diskSummary.usedPct)">
                    {{ t('dashboard.storageWidget.freeSuffix', { free: formatBytes(diskSummary.freeBytes) }) }}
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

            <div v-if="libraryStorageRows.length === 0" class="flex flex-col items-center gap-2 py-4 text-center text-muted-foreground">
              <p>{{ t('dashboard.storageWidget.empty') }}</p>
              <Button v-if="canManageLibraries" as-child size="sm" variant="outline" class="h-10 sm:h-8 text-xs">
                <RouterLink to="/settings/libraries">{{ t('dashboard.storageWidget.addLibrary') }}</RouterLink>
              </Button>
            </div>
            <RouterLink
              v-for="lib in libraryStorageRows"
              :key="lib.id"
              :to="`/library/${lib.id}`"
              class="block min-h-11 space-y-1.5 rounded-md p-2.5 sm:p-2 transition-colors hover:bg-accent/40"
            >
              <div class="flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5">
                <span class="min-w-0 truncate font-medium">{{ lib.name }}</span>
                <span class="shrink-0 font-mono tabular-nums text-muted-foreground">
                  {{ t('dashboard.storageWidget.titleCount', lib.count) }} · {{ formatBytes(lib.bytes) }}
                  <template v-if="lib.disk"> · {{ t('dashboard.storageWidget.freeSuffix', { free: formatBytes(lib.disk.freeBytes) }) }}</template>
                </span>
              </div>
              <div class="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                <div class="h-full bg-primary transition-all" :style="{ width: `${Math.max(2, lib.pct)}%` }" />
              </div>
            </RouterLink>
          </CardContent>
        </Card>

        <!-- WIDGET: SERVICES & INTEGRATIONS -->
        <Card v-else-if="w.id === 'services'">
          <CardHeader class="flex flex-col gap-2 space-y-0 pb-3 sm:flex-row sm:items-center sm:justify-between">
            <CardTitle class="text-sm">{{ t('dashboard.widgets.services.title') }}</CardTitle>
            <RouterLink
              v-if="canManageSystem"
              to="/settings/downloads"
              class="text-xs font-medium text-muted-foreground transition-colors hover:text-foreground"
            >
              {{ t('dashboard.servicesWidget.configure') }}
            </RouterLink>
          </CardHeader>
          <CardContent class="space-y-2 text-xs">
            <div v-if="!canViewQueue && !canManageSystem" class="py-4 text-center text-muted-foreground">
              {{ t('dashboard.servicesWidget.requiresPermission') }}
            </div>
            <template v-else>
              <div
                v-for="c in queue?.clients ?? []"
                :key="c.client_id"
                class="space-y-0.5 py-1"
              >
                <div class="flex items-center justify-between gap-2">
                  <span class="flex min-w-0 items-center gap-2">
                    <span class="size-2 shrink-0 rounded-full" :class="c.ok ? 'bg-emerald-400' : 'bg-destructive'" />
                    <span class="truncate font-medium">{{ c.client_name }}</span>
                  </span>
                  <span class="shrink-0 font-mono tabular-nums" :class="c.ok ? 'text-muted-foreground' : 'text-destructive'">
                    {{ c.ok ? t('dashboard.servicesWidget.queuedCount', { count: c.items_count }) : t('dashboard.servicesWidget.offline') }}
                  </span>
                </div>
                <p v-if="!c.ok && c.error" class="line-clamp-2 break-words pl-4 text-[11px] text-destructive">
                  {{ c.error }}
                </p>
              </div>
              <div v-if="canManageSystem" class="space-y-1 py-1">
                <div class="flex items-center justify-between gap-2">
                  <span class="flex min-w-0 items-center gap-2">
                    <span
                      class="size-2 shrink-0 rounded-full"
                      :class="unhealthyIndexersCount > 0 ? 'bg-amber-400' : 'bg-emerald-400'"
                    />
                    <span class="truncate font-medium">{{ t('dashboard.servicesWidget.indexers') }}</span>
                  </span>
                  <RouterLink
                    to="/settings/indexers"
                    class="shrink-0 font-mono tabular-nums hover:underline"
                    :class="unhealthyIndexersCount > 0 ? 'text-amber-700 dark:text-amber-400' : 'text-muted-foreground'"
                  >
                    {{
                      unhealthyIndexersCount > 0
                        ? t('dashboard.servicesWidget.warningCount', unhealthyIndexersCount)
                        : t('dashboard.servicesWidget.enabledCount', { count: indexers.filter((i) => i.enabled).length })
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
              <div v-if="canManageSystem && (overview?.services.media_servers_total ?? 0) > 0" class="flex items-center justify-between gap-2 py-1">
                <span class="flex min-w-0 items-center gap-2">
                  <span
                    class="size-2 shrink-0 rounded-full"
                    :class="(overview?.services.media_servers_error ?? 0) > 0 ? 'bg-amber-400' : 'bg-emerald-400'"
                  />
                  <span class="truncate font-medium">{{ t('dashboard.servicesWidget.mediaServers') }}</span>
                </span>
                <RouterLink
                  to="/settings/media-servers"
                  class="shrink-0 font-mono tabular-nums text-muted-foreground hover:underline"
                >
                  {{ t('dashboard.servicesWidget.enabledCount', { count: overview?.services.media_servers_enabled ?? 0 }) }}
                </RouterLink>
              </div>
              <p
                v-if="(queue?.clients ?? []).length === 0 && (!canManageSystem || (indexers.length === 0 && (overview?.services.media_servers_total ?? 0) === 0))"
                class="py-3 text-center text-muted-foreground"
              >
                {{ t('dashboard.servicesWidget.empty') }}
              </p>
            </template>
          </CardContent>
        </Card>

        <!-- WIDGET: UPCOMING RELEASES (NEXT 14 DAYS) -->
        <Card v-else-if="w.id === 'upcoming'">
          <CardHeader class="flex flex-col gap-2 space-y-0 pb-3 sm:flex-row sm:items-center sm:justify-between">
            <CardTitle class="text-sm">{{ t('dashboard.upcomingWidget.title') }}</CardTitle>
            <RouterLink
              v-if="canViewCalendar"
              to="/calendar"
              class="text-xs font-medium text-muted-foreground transition-colors hover:text-foreground"
            >
              {{ t('dashboard.upcomingWidget.calendarLink') }}
            </RouterLink>
          </CardHeader>
          <CardContent class="space-y-1.5 text-xs">
            <div v-if="upcomingCalendarItems.length === 0" class="py-4 text-center text-muted-foreground">
              {{ t('dashboard.upcomingWidget.empty') }}
            </div>
            <RouterLink
              v-for="ev in upcomingCalendarItems"
              :key="ev.id"
              :to="`/media/${ev.media_item_id}`"
              class="flex min-h-11 sm:min-h-10 items-center justify-between gap-2.5 rounded-md px-2.5 py-2 transition-colors hover:bg-accent/50"
            >
              <div class="flex min-w-0 items-center gap-2.5">
                <span
                  class="shrink-0 rounded border px-1.5 py-0.5 text-[10px] font-semibold uppercase tabular-nums"
                  :class="upcomingDateBadge(ev.date).cls"
                >
                  {{ upcomingDateBadge(ev.date).label }}
                </span>
                <div class="min-w-0">
                  <p class="truncate font-medium">{{ ev.media_title }}</p>
                  <p class="truncate text-[11px] text-muted-foreground capitalize">
                    {{ formatCalendarEventSubtitle(ev) }}
                  </p>
                </div>
              </div>
              <Badge variant="outline" class="shrink-0 text-[10px] uppercase">
                {{ ev.media_type === 'movies' ? t('common.mediaTypes.movies') : t('common.mediaTypes.tv') }}
              </Badge>
            </RouterLink>
          </CardContent>
        </Card>

        <!-- WIDGET: BACKGROUND TASKS -->
        <Card v-else-if="w.id === 'activity'">
          <CardHeader class="flex flex-col gap-2 space-y-0 pb-3 sm:flex-row sm:items-center sm:justify-between">
            <CardTitle class="text-sm">{{ t('dashboard.widgets.activity.title') }}</CardTitle>
            <RouterLink
              v-if="canManageSystem"
              to="/settings/system"
              class="text-xs font-medium text-muted-foreground transition-colors hover:text-foreground"
            >
              {{ t('dashboard.tasksWidget.systemLink') }}
            </RouterLink>
          </CardHeader>
          <CardContent class="space-y-1.5 text-xs">
            <div v-if="tasks.length === 0" class="py-4 text-center text-muted-foreground">
              {{ canManageSystem ? t('dashboard.tasksWidget.empty') : t('dashboard.tasksWidget.requiresPermission') }}
            </div>
            <div
              v-for="task in tasks.slice(0, 6)"
              :key="task.id"
              class="flex min-h-11 sm:min-h-9 items-center justify-between gap-2 py-1"
            >
              <div class="min-w-0">
                <p class="truncate font-medium">{{ task.name }}</p>
                <p class="text-[11px] text-muted-foreground">
                  {{
                    task.last_run_at
                      ? t('dashboard.tasksWidget.lastRun', { relative: formatRelativeTime(task.last_run_at, Date.now(), locale) })
                      : t('dashboard.tasksWidget.neverRun')
                  }}
                </p>
              </div>
              <Button
                v-if="canManageSystem"
                size="icon"
                variant="ghost"
                class="size-10 sm:size-7 shrink-0"
                :aria-label="t('dashboard.tasksWidget.runNowAria', { name: task.name })"
                :disabled="Boolean(runningTaskIds[task.id])"
                @click="runTaskNow(task)"
              >
                <RefreshCw v-if="runningTaskIds[task.id]" class="size-3.5 animate-spin" />
                <Play v-else class="size-3.5" />
              </Button>
            </div>
          </CardContent>
        </Card>
      </div>
    </div>

    <AddMediaModal
      :open="showAddModal"
      :target="addModalTarget"
      :libraries="libraries"
      @close="showAddModal = false; addModalTarget = null"
      @added="onMediaAdded"
    />
  </div>
</template>

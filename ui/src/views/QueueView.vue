<script setup lang="ts">
import {
  TriangleAlert,
  Ban,
  CircleCheck,
  Clock,
  Download,
  ExternalLink,
  FolderInput,
  History,
  Play,
  RefreshCw,
  RotateCcw,
  Search,
  Settings,
  Trash2,
  X,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'
import { formatBytes, formatRelativeDate } from '@/lib/libraryView'
import { useAuthStore } from '@/stores/auth'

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
  client_type: string
  protocol: string
  external_id: string
  title: string
  category: string | null
  status: string
  size_bytes: number
  remaining_bytes: number
  progress_pct: number
  download_speed_bps: number
  eta_seconds: number | null
  remote_output_path: string | null
  mapped_output_path: string | null
  error_message: string | null
}

interface QueueResponse {
  clients: QueueClientStatus[]
  items: QueueItem[]
}

interface BlocklistItem {
  id: string
  protocol: string
  release_title: string
  reason: string
  created_at: string
}

interface TrackedDownloadItem {
  id: string
  client_id: string
  client_name: string | null
  external_id: string | null
  protocol: string
  category: string | null
  release_title: string
  indexer_name: string | null
  media_item_id: string | null
  media_title: string | null
  version_target_id: string | null
  episode_ids: string[]
  quality: string | null
  custom_format_score: number | null
  size_bytes: number | null
  state: string
  status_message: string | null
  retry_count: number
  fallback_triggered: boolean
  grabbed_at: string
  imported_at: string | null
  updated_at: string
}

interface ActivityHistoryItem {
  id: string
  event_type: string
  media_item_id: string | null
  media_title: string | null
  version_target_id: string | null
  episode_id: string | null
  tracked_download_id: string | null
  source_title: string
  quality: string | null
  custom_format_score: number | null
  protocol: string | null
  indexer_name: string | null
  download_client_name: string | null
  details: Record<string, unknown>
  created_at: string
}

interface PendingDelayedGrabItem {
  id: string
  media_item_id: string
  media_title: string | null
  version_target_id: string
  episode_ids: string[]
  indexer_name: string | null
  protocol: string
  release_title: string
  quality: string | null
  custom_format_score: number | null
  size_bytes: number | null
  reason: string
  published_at: string
  grab_after_at: string
  state: string
}

const auth = useAuthStore()
const canManageQueue = computed(() => auth.hasPermission('queue.manage'))
const canManageSettings = computed(() => auth.hasPermission('system.settings'))

const activeTab = ref<'active' | 'completed' | 'history' | 'blocklist'>('active')
const queue = ref<QueueResponse | null>(null)
const tracked = ref<TrackedDownloadItem[]>([])
const delayed = ref<PendingDelayedGrabItem[]>([])
const history = ref<ActivityHistoryItem[]>([])
const blocklist = ref<BlocklistItem[]>([])
const loading = ref(false)
const autoRefresh = ref(true)
const search = ref('')
const clientFilter = ref('')
const error = ref<string | null>(null)
const notice = ref<string | null>(null)
const busyKeys = ref<Record<string, boolean>>({})

function isBusy(key: string): boolean {
  return Boolean(busyKeys.value[key])
}

function setBusy(key: string, val: boolean) {
  if (val) {
    busyKeys.value = { ...busyKeys.value, [key]: true }
  } else {
    const next = { ...busyKeys.value }
    delete next[key]
    busyKeys.value = next
  }
}

// Remove / Blocklist confirmation modal
const removeModalTarget = ref<QueueItem | null>(null)
const removeModalBlocklist = ref(false)
const removeModalDeleteFiles = ref(false)
const removeModalSubmitting = ref(false)
const removeModalError = ref<string | null>(null)

// Blocklist delete confirmation modal
const blocklistDeleteTarget = ref<BlocklistItem | null>(null)
const blocklistDeleteSubmitting = ref(false)

// Manual Import Modal
interface ManualImportFileCandidate {
  path: string
  filename: string
  size_bytes: number
}

interface ManualImportEpisodeOption {
  id: string
  season_number: number
  episode_number: number
  title: string | null
}

interface ManualImportCandidatesResponse {
  media_item_id: string | null
  media_title: string | null
  media_type: string | null
  version_target_id: string | null
  target_label: string | null
  default_source_path: string | null
  candidate_files: ManualImportFileCandidate[]
  episodes: ManualImportEpisodeOption[]
}

const manualTarget = ref<TrackedDownloadItem | null>(null)
const manualSourcePath = ref('')
const manualVersionTargetId = ref('')
const manualEpisodeId = ref('')
const manualMode = ref<'hardlink_or_copy' | 'move' | 'copy'>('hardlink_or_copy')
const manualSubmitting = ref(false)
const manualError = ref<string | null>(null)
const manualLoadingCandidates = ref(false)
const manualCandidates = ref<ManualImportCandidatesResponse | null>(null)

let pollTimer: ReturnType<typeof setInterval> | null = null
let loadSeq = 0
let pollInFlight = false

const unhealthyClients = computed(() =>
  (queue.value?.clients ?? []).filter((c) => !c.ok && c.error),
)

function isCompletedItem(item: QueueItem): boolean {
  const s = item.status.toLowerCase()
  if (s === 'unpacking' || s === 'moving' || s === 'failed' || s === 'error') return false
  return s === 'completed' || s === 'seeding' || s === 'complete' || item.progress_pct >= 100
}

function shouldShowTrackedBadge(item: QueueItem): boolean {
  const t = trackedForItem(item)
  if (!t) return false
  const ts = t.state.toLowerCase()
  // Only show the secondary Marquee lifecycle pill when it conveys distinct workflow state
  // (never duplicate Downloading+Downloading, Downloading+Queued, or Completed+Downloading).
  return (
    ts === 'needs_manual_import' ||
    ts === 'importing' ||
    ts === 'relocating' ||
    ts === 'imported' ||
    (ts === 'failed' && item.status.toLowerCase() !== 'failed')
  )
}

const allItems = computed(() => queue.value?.items ?? [])

const activeItems = computed(() => allItems.value.filter((i) => !isCompletedItem(i)))
const completedItems = computed(() => allItems.value.filter((i) => isCompletedItem(i)))

const visibleQueueItems = computed(() => {
  const base = activeTab.value === 'completed' ? completedItems.value : activeItems.value
  const q = search.value.trim().toLowerCase()
  return base.filter((item) => {
    if (clientFilter.value && item.client_id !== clientFilter.value) return false
    if (q && !item.title.toLowerCase().includes(q) && !(item.category || '').toLowerCase().includes(q)) {
      return false
    }
    return true
  })
})

const visibleBlocklist = computed(() => {
  const q = search.value.trim().toLowerCase()
  if (!q) return blocklist.value
  return blocklist.value.filter(
    (b) => b.release_title.toLowerCase().includes(q) || b.reason.toLowerCase().includes(q),
  )
})

const visibleHistory = computed(() => {
  const q = search.value.trim().toLowerCase()
  if (!q) return history.value
  return history.value.filter(
    (h) =>
      h.source_title.toLowerCase().includes(q) ||
      h.event_type.toLowerCase().includes(q) ||
      (h.media_title || '').toLowerCase().includes(q) ||
      (h.indexer_name || '').toLowerCase().includes(q),
  )
})

const trackedByQueueKey = computed(() => {
  const map = new Map<string, TrackedDownloadItem>()
  for (const t of tracked.value) {
    if (t.external_id) {
      map.set(`${t.client_id}:${t.external_id}`, t)
    }
  }
  return map
})

const manualAttentionItems = computed(() =>
  tracked.value.filter((t) => t.state === 'needs_manual_import'),
)

function trackedForItem(item: QueueItem): TrackedDownloadItem | undefined {
  return trackedByQueueKey.value.get(`${item.client_id}:${item.external_id}`)
}

function trackedStateLabel(state: string): string {
  switch (state) {
    case 'queued':
      return 'Queued'
    case 'downloading':
      return 'Downloading'
    case 'relocating':
      return 'Relocating'
    case 'importing':
      return 'Importing'
    case 'imported_seeding':
      return 'Imported (Seeding)'
    case 'imported':
      return 'Imported'
    case 'needs_manual_import':
      return 'Needs Manual Import'
    case 'failed':
      return 'Failed'
    default:
      return state
  }
}

function trackedStateClass(state: string): string {
  switch (state) {
    case 'imported':
    case 'imported_seeding':
      return 'bg-emerald-500/15 text-emerald-400'
    case 'needs_manual_import':
      return 'bg-amber-500/15 text-amber-300'
    case 'failed':
      return 'bg-destructive/15 text-destructive'
    case 'relocating':
    case 'importing':
      return 'bg-sky-500/15 text-sky-400'
    default:
      return 'bg-primary/15 text-primary'
  }
}

function historyBadgeClass(eventType: string): string {
  switch (eventType) {
    case 'imported':
      return 'bg-emerald-500/15 text-emerald-400'
    case 'upgraded':
      return 'bg-violet-500/15 text-violet-300'
    case 'relocated':
      return 'bg-sky-500/15 text-sky-400'
    case 'failed':
    case 'import_failed':
    case 'blocklisted':
      return 'bg-destructive/15 text-destructive'
    default:
      return 'bg-primary/15 text-primary'
  }
}

const totalSpeedBps = computed(() =>
  activeItems.value.reduce((sum, i) => sum + (i.download_speed_bps || 0), 0),
)

function formatSpeed(bps: number): string {
  if (!bps || bps <= 0) return '0 B/s'
  return `${formatBytes(bps)}/s`
}

function formatEta(secs: number | null): string {
  if (secs == null || secs < 0 || secs > 86400 * 30) return '—'
  if (secs < 60) return `${secs}s`
  const mins = Math.floor(secs / 60)
  if (mins < 60) return `${mins}m ${secs % 60}s`
  const hrs = Math.floor(mins / 60)
  return `${hrs}h ${mins % 60}m`
}

function statusBadgeClass(status: string): string {
  const s = status.toLowerCase()
  if (s === 'failed' || s === 'error') return 'bg-destructive/15 text-destructive'
  if (s === 'completed' || s === 'seeding' || s === 'complete') return 'bg-emerald-500/15 text-emerald-400'
  if (s === 'paused' || s === 'queued') return 'bg-amber-500/15 text-amber-400'
  return 'bg-primary/15 text-primary'
}

function formatCountdown(iso: string): string {
  const diffMs = new Date(iso).getTime() - Date.now()
  if (diffMs <= 0) return 'Due now'
  const mins = Math.ceil(diffMs / 60000)
  if (mins < 60) return `in ${mins}m`
  const hrs = Math.floor(mins / 60)
  const rem = mins % 60
  return rem > 0 ? `in ${hrs}h ${rem}m` : `in ${hrs}h`
}

async function grabDelayedNow(item: PendingDelayedGrabItem) {
  if (isBusy(item.id)) return
  setBusy(item.id, true)
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/downloads/delayed/${encodeURIComponent(item.id)}/grab-now`, {
      method: 'POST',
    })
    notice.value = `Grabbed "${item.release_title}" immediately.`
    await loadAll(true)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to grab delayed release'
  } finally {
    setBusy(item.id, false)
  }
}

async function cancelDelayed(item: PendingDelayedGrabItem) {
  if (isBusy(item.id)) return
  setBusy(item.id, true)
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/downloads/delayed/${encodeURIComponent(item.id)}`, {
      method: 'DELETE',
    })
    delayed.value = delayed.value.filter((d) => d.id !== item.id)
    notice.value = `Cancelled delayed grab "${item.release_title}".`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to cancel delayed release'
  } finally {
    setBusy(item.id, false)
  }
}

async function loadAll(silent = false) {
  if (silent && pollInFlight) return
  const seq = ++loadSeq
  pollInFlight = true
  if (!silent) {
    loading.value = true
    error.value = null
  }
  try {
    const [qRes, tRes, dRes, hRes, blRes] = await Promise.all([
      apiFetch<QueueResponse>('/api/v1/downloads/queue'),
      apiFetch<TrackedDownloadItem[]>('/api/v1/downloads/tracked').catch(() => []),
      apiFetch<PendingDelayedGrabItem[]>('/api/v1/downloads/delayed').catch(() => []),
      apiFetch<ActivityHistoryItem[]>('/api/v1/downloads/history?limit=150').catch(() => []),
      apiFetch<BlocklistItem[]>('/api/v1/downloads/blocklist').catch(() => []),
    ])
    if (seq !== loadSeq) return
    queue.value = qRes
    tracked.value = tRes
    delayed.value = dRes
    history.value = hRes
    blocklist.value = blRes
  } catch (err) {
    if (seq !== loadSeq) return
    if (!silent) {
      error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load download queue'
    }
  } finally {
    pollInFlight = false
    if (!silent && seq === loadSeq) loading.value = false
  }
}

async function dismissTrackedDownload(item: TrackedDownloadItem) {
  if (isBusy(item.id)) return
  setBusy(item.id, true)
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/downloads/tracked/${encodeURIComponent(item.id)}/dismiss`, {
      method: 'POST',
    })
    notice.value = `Dismissed "${item.release_title}".`
    await loadAll(true)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to dismiss item'
  } finally {
    setBusy(item.id, false)
  }
}

async function retryTrackedImport(item: TrackedDownloadItem) {
  if (isBusy(item.id)) return
  setBusy(item.id, true)
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{ message?: string }>(
      `/api/v1/downloads/tracked/${encodeURIComponent(item.id)}/retry-import`,
      { method: 'POST' },
    )
    notice.value = res.message || `Retried import for "${item.release_title}".`
    await loadAll(true)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to retry import'
  } finally {
    setBusy(item.id, false)
  }
}

async function openManualImport(item: TrackedDownloadItem, suggestedPath?: string | null) {
  manualTarget.value = item
  manualSourcePath.value = suggestedPath || ''
  manualVersionTargetId.value = item.version_target_id || ''
  manualEpisodeId.value = item.episode_ids[0] || ''
  manualMode.value = item.protocol === 'usenet' ? 'move' : 'hardlink_or_copy'
  manualError.value = null
  manualCandidates.value = null
  manualLoadingCandidates.value = true
  try {
    const res = await apiFetch<ManualImportCandidatesResponse>(
      `/api/v1/downloads/tracked/${encodeURIComponent(item.id)}/candidates`,
    )
    if (manualTarget.value?.id !== item.id) return
    manualCandidates.value = res
    if (!manualSourcePath.value && res.default_source_path) {
      manualSourcePath.value = res.default_source_path
    } else if (!manualSourcePath.value && res.candidate_files.length > 0) {
      manualSourcePath.value = res.candidate_files[0]!.path
    }
    if (!manualVersionTargetId.value && res.version_target_id) {
      manualVersionTargetId.value = res.version_target_id
    }
  } catch {
    // Non-fatal: user can still enter/edit the path manually.
  } finally {
    manualLoadingCandidates.value = false
  }
}

function closeManualImport() {
  if (manualSubmitting.value) return
  manualTarget.value = null
  manualCandidates.value = null
  manualError.value = null
}

async function submitManualImport() {
  if (!manualTarget.value || manualSubmitting.value) return
  manualSubmitting.value = true
  manualError.value = null
  try {
    const res = await apiFetch<{ relative_path: string; transfer_method: string }>(
      `/api/v1/downloads/tracked/${encodeURIComponent(manualTarget.value.id)}/manual-import`,
      {
        method: 'POST',
        body: JSON.stringify({
          source_path: manualSourcePath.value.trim(),
          version_target_id: manualVersionTargetId.value.trim(),
          episode_id: manualEpisodeId.value.trim() || null,
          mode: manualMode.value,
        }),
      },
    )
    notice.value = `Manually imported via ${res.transfer_method} → ${res.relative_path}`
    manualTarget.value = null
    manualError.value = null
    await loadAll(true)
  } catch (err) {
    manualError.value = err instanceof ApiError ? err.displayMessage() : 'Manual import failed'
  } finally {
    manualSubmitting.value = false
  }
}

async function researchFromHistory(entry: ActivityHistoryItem) {
  if (!entry.media_item_id || isBusy(entry.id)) return
  setBusy(entry.id, true)
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{ message: string }>('/api/v1/indexers/auto-search', {
      method: 'POST',
      body: JSON.stringify({
        media_item_id: entry.media_item_id,
        version_target_id: entry.version_target_id || null,
        episode_ids: entry.episode_id ? [entry.episode_id] : [],
      }),
    })
    notice.value = res.message
    await loadAll(true)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Re-search failed'
  } finally {
    setBusy(entry.id, false)
  }
}

function openRemoveModal(item: QueueItem, opts: { blocklist?: boolean } = {}) {
  removeModalTarget.value = item
  removeModalBlocklist.value = Boolean(opts.blocklist)
  // Always default deleteFiles to false so users explicitly opt in to deleting files from disk.
  removeModalDeleteFiles.value = false
  removeModalError.value = null
}

function closeRemoveModal() {
  if (removeModalSubmitting.value) return
  removeModalTarget.value = null
  removeModalError.value = null
}

async function confirmRemoveQueueItem() {
  const item = removeModalTarget.value
  if (!item || removeModalSubmitting.value) return
  const key = `${item.client_id}:${item.external_id}`
  removeModalSubmitting.value = true
  setBusy(key, true)
  removeModalError.value = null
  notice.value = null
  try {
    const params = new URLSearchParams()
    if (removeModalDeleteFiles.value) params.set('delete_files', 'true')
    if (removeModalBlocklist.value) {
      params.set('blocklist', 'true')
      params.set('release_title', item.title)
      params.set('reason', 'Removed from queue by user')
    }
    const qs = params.toString()
    await apiFetch(
      `/api/v1/downloads/queue/${encodeURIComponent(item.client_id)}/${encodeURIComponent(item.external_id)}${qs ? `?${qs}` : ''}`,
      { method: 'DELETE' },
    )
    notice.value = removeModalBlocklist.value
      ? `Removed & blocklisted "${item.title}".`
      : `Removed "${item.title}" from ${item.client_name}.`
    removeModalTarget.value = null
    await loadAll(true)
  } catch (err) {
    removeModalError.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to remove queue item'
  } finally {
    removeModalSubmitting.value = false
    setBusy(key, false)
  }
}

function openBlocklistDeleteModal(entry: BlocklistItem) {
  blocklistDeleteTarget.value = entry
}

async function confirmRemoveBlocklistEntry() {
  const entry = blocklistDeleteTarget.value
  if (!entry || blocklistDeleteSubmitting.value) return
  blocklistDeleteSubmitting.value = true
  setBusy(entry.id, true)
  error.value = null
  try {
    await apiFetch(`/api/v1/downloads/blocklist/${encodeURIComponent(entry.id)}`, { method: 'DELETE' })
    blocklist.value = blocklist.value.filter((b) => b.id !== entry.id)
    blocklistDeleteTarget.value = null
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove blocklist entry'
  } finally {
    blocklistDeleteSubmitting.value = false
    setBusy(entry.id, false)
  }
}

function onGlobalKeydown(e: KeyboardEvent) {
  if (e.key !== 'Escape') return
  if (manualTarget.value && !manualSubmitting.value) {
    closeManualImport()
  } else if (removeModalTarget.value && !removeModalSubmitting.value) {
    closeRemoveModal()
  } else if (blocklistDeleteTarget.value && !blocklistDeleteSubmitting.value) {
    blocklistDeleteTarget.value = null
  }
}

onMounted(() => {
  loadAll()
  window.addEventListener('keydown', onGlobalKeydown)
  pollTimer = setInterval(() => {
    if (
      autoRefresh.value &&
      !manualTarget.value &&
      !removeModalTarget.value &&
      !blocklistDeleteTarget.value
    ) {
      loadAll(true)
    }
  }, 5000)
})

const queueTabs = computed<PageTabItem<'active' | 'completed' | 'history' | 'blocklist'>[]>(() => [
  { id: 'active', label: 'Downloading & Queued', icon: Download, count: activeItems.value.length },
  { id: 'completed', label: 'Completed', icon: CircleCheck, count: completedItems.value.length },
  { id: 'history', label: 'Activity History', icon: History, count: history.value.length },
  { id: 'blocklist', label: 'Blocklist', icon: Ban, count: blocklist.value.length },
])

onBeforeUnmount(() => {
  if (pollTimer) clearInterval(pollTimer)
  window.removeEventListener('keydown', onGlobalKeydown)
})
</script>

<template>
  <div class="w-full space-y-5">
      <!-- Top Header & Live Stats -->
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <div class="flex items-center gap-2">
            <h1 class="text-lg font-semibold tracking-tight">Downloads &amp; Queue</h1>
            <Badge variant="secondary" class="font-mono text-xs">
              {{ activeItems.length }} active
            </Badge>
            <Badge v-if="totalSpeedBps > 0" variant="secondary" class="font-mono text-xs text-emerald-400">
              ↓ {{ formatSpeed(totalSpeedBps) }}
            </Badge>
          </div>
          <p class="text-xs text-muted-foreground">
            Live queue across all configured download clients, completed transfers, and release blocklist.
          </p>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <label class="flex h-10 sm:h-8 cursor-pointer items-center gap-1.5 rounded-md border bg-card px-2.5 text-xs">
            <input v-model="autoRefresh" type="checkbox" class="accent-primary" />
            <span>Auto-refresh (5s)</span>
          </label>
          <Button size="sm" variant="outline" class="h-10 sm:h-8 text-xs" :disabled="loading" @click="loadAll()">
            <RefreshCw class="size-3.5" :class="{ 'animate-spin': loading }" />
            Refresh
          </Button>
          <Button v-if="canManageSettings" as-child size="sm" variant="secondary" class="h-10 sm:h-8 text-xs">
            <RouterLink to="/settings/downloads">
              <Settings class="size-3.5" />
              Download Clients
            </RouterLink>
          </Button>
        </div>
      </div>

      <!-- Connected Client Health Strip -->
      <div v-if="queue && queue.clients.length > 0" class="space-y-2">
        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            class="min-h-9 sm:min-h-0 cursor-pointer rounded-md border px-2.5 py-1 text-xs transition-colors"
            :class="clientFilter === '' ? 'border-primary bg-primary text-primary-foreground font-medium' : 'bg-card hover:bg-accent'"
            @click="clientFilter = ''"
          >
            All Clients ({{ allItems.length }})
          </button>
          <button
            v-for="c in queue.clients"
            :key="c.client_id"
            type="button"
            class="flex min-h-9 sm:min-h-0 cursor-pointer items-center gap-1.5 rounded-md border px-2.5 py-1 text-xs transition-colors"
            :class="clientFilter === c.client_id ? 'border-primary bg-accent font-medium' : 'bg-card hover:bg-accent/60'"
            :title="c.error || `${c.client_name}: ${c.items_count} item(s)`"
            @click="clientFilter = clientFilter === c.client_id ? '' : c.client_id"
          >
            <span class="size-2 rounded-full" :class="c.ok ? 'bg-emerald-400' : 'bg-destructive'" />
            <span>{{ c.client_name }}</span>
            <span class="font-mono text-muted-foreground">({{ c.items_count }})</span>
          </button>
        </div>
        <div
          v-if="unhealthyClients.length > 0"
          class="space-y-1 rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive"
        >
          <div v-for="c in unhealthyClients" :key="c.client_id" class="flex items-start gap-1.5">
            <TriangleAlert class="mt-0.5 size-3.5 shrink-0" />
            <span class="min-w-0 break-all"><span class="font-medium">{{ c.client_name }}:</span> {{ c.error }}</span>
          </div>
        </div>
      </div>

      <!-- Tabs + Search -->
      <PageTabs
        v-model="activeTab"
        :tabs="queueTabs"
        aria-label="Queue sections"
      >
        <template #actions>
          <div class="relative w-full sm:w-72">
            <Search class="pointer-events-none absolute left-2.5 top-2.5 size-3.5 text-muted-foreground" />
            <Input v-model="search" placeholder="Filter queue or release…" class="h-10 pl-8 text-base sm:h-8 sm:text-xs" />
          </div>
        </template>
      </PageTabs>

      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-xs text-destructive"
      >
        {{ error }}
      </div>

      <div
        v-if="notice"
        class="rounded-md border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-400"
      >
        {{ notice }}
      </div>

      <!-- Delayed · Waiting Releases -->
      <div
        v-if="delayed.length > 0 && activeTab === 'active'"
        class="space-y-2 rounded-lg border border-sky-500/35 bg-sky-500/5 p-3.5 text-xs"
      >
        <div class="flex items-center gap-2 font-medium text-sky-400">
          <Clock class="size-4" />
          {{ delayed.length }} release(s) delayed by Delay Profile
        </div>
        <div
          v-for="d in delayed"
          :key="d.id"
          class="flex flex-wrap items-center justify-between gap-2 rounded border border-sky-500/25 bg-background/70 px-3 py-2"
        >
          <div class="min-w-0 flex-1 space-y-0.5">
            <div class="flex flex-wrap items-center gap-2">
              <Badge variant="secondary" class="bg-sky-500/15 text-[10px] text-sky-400">
                Delayed · Waiting
              </Badge>
              <span class="break-all font-medium">{{ d.release_title }}</span>
              <Badge variant="outline" class="text-[10px] uppercase">{{ d.protocol }}</Badge>
              <Badge v-if="d.quality" variant="secondary" class="text-[10px]">{{ d.quality }}</Badge>
              <RouterLink
                :to="`/media/${d.media_item_id}`"
                class="inline-flex items-center gap-1 text-primary hover:underline"
              >
                {{ d.media_title || 'View Media' }}
                <ExternalLink class="size-3" />
              </RouterLink>
            </div>
            <p class="text-muted-foreground">
              {{ d.reason }} · Grabs {{ formatCountdown(d.grab_after_at) }}
              <span v-if="d.indexer_name"> · {{ d.indexer_name }}</span>
            </p>
          </div>
          <div v-if="canManageQueue" class="flex shrink-0 items-center gap-1.5">
            <Button
              size="sm"
              class="h-10 text-xs sm:h-7 sm:text-[11px]"
              :disabled="isBusy(d.id)"
              @click="grabDelayedNow(d)"
            >
              <Play class="size-3" />
              Grab Now
            </Button>
            <Button
              size="sm"
              variant="outline"
              class="h-10 text-xs text-destructive sm:h-7 sm:text-[11px]"
              :disabled="isBusy(d.id)"
              @click="cancelDelayed(d)"
            >
              Cancel
            </Button>
          </div>
        </div>
      </div>

      <!-- Needs Manual Import Attention Strip -->
      <div
        v-if="manualAttentionItems.length > 0 && (activeTab === 'active' || activeTab === 'completed')"
        class="space-y-2 rounded-lg border border-amber-500/40 bg-amber-500/10 p-3.5 text-xs"
      >
        <div class="flex items-center gap-2 font-medium text-amber-300">
          <TriangleAlert class="size-4" />
          {{ manualAttentionItems.length }} download(s) need manual import
        </div>
        <div
          v-for="t in manualAttentionItems"
          :key="t.id"
          class="flex flex-wrap items-center justify-between gap-2 rounded border border-amber-500/30 bg-background/60 px-3 py-2"
        >
          <div class="min-w-0 flex-1 space-y-0.5">
            <div class="flex flex-wrap items-center gap-2">
              <span class="break-all font-medium">{{ t.release_title }}</span>
              <RouterLink
                v-if="t.media_item_id"
                :to="`/media/${t.media_item_id}`"
                class="inline-flex items-center gap-1 text-primary hover:underline"
              >
                {{ t.media_title || 'View Media' }}
                <ExternalLink class="size-3" />
              </RouterLink>
            </div>
            <p v-if="t.status_message" class="break-all text-amber-300/90">{{ t.status_message }}</p>
          </div>
          <div v-if="canManageQueue" class="flex shrink-0 items-center gap-1.5">
            <Button
              size="sm"
              variant="outline"
              class="h-10 text-xs sm:h-7 sm:text-[11px]"
              :disabled="isBusy(t.id)"
              @click="retryTrackedImport(t)"
            >
              <RotateCcw class="size-3" />
              Retry Import
            </Button>
            <Button size="sm" class="h-10 text-xs sm:h-7 sm:text-[11px]" @click="openManualImport(t)">
              <FolderInput class="size-3" />
              Manual Import
            </Button>
            <Button
              size="sm"
              variant="ghost"
              class="h-10 text-xs text-muted-foreground hover:text-foreground sm:h-7 sm:text-[11px]"
              :disabled="isBusy(t.id)"
              @click="dismissTrackedDownload(t)"
            >
              <X class="size-3" />
              Dismiss
            </Button>
          </div>
        </div>
      </div>

      <!-- No Clients Configured -->
      <Card v-if="!loading && queue && queue.clients.length === 0 && activeTab !== 'blocklist' && activeTab !== 'history'">
        <CardContent class="flex flex-col items-center justify-center py-14 text-center">
          <Download class="size-9 text-muted-foreground/50" />
          <h2 class="mt-3 text-sm font-medium">No download clients configured</h2>
          <p class="mt-1 max-w-sm text-xs text-muted-foreground">
            Connect qBittorrent, Transmission, Deluge, SABnzbd, or NZBGet in Settings to monitor live downloads and completed transfers here.
          </p>
          <Button v-if="canManageSettings" as-child size="sm" class="mt-4">
            <RouterLink to="/settings/downloads">Configure Download Clients</RouterLink>
          </Button>
        </CardContent>
      </Card>

      <!-- Active / Completed Queue Table -->
      <template v-else-if="activeTab === 'active' || activeTab === 'completed'">
        <div
          v-if="!loading && visibleQueueItems.length === 0"
          class="flex flex-col items-center justify-center rounded-lg border border-dashed py-14 text-center"
        >
          <CircleCheck v-if="activeTab === 'active'" class="size-8 text-muted-foreground/50" />
          <Download v-else class="size-8 text-muted-foreground/50" />
          <p class="mt-2.5 text-sm font-medium">
            {{ activeTab === 'active' ? 'Queue is empty' : 'No completed transfers' }}
          </p>
          <p class="mt-1 text-xs text-muted-foreground">
            {{ activeTab === 'active' ? 'All downloads have finished or nothing is currently queued.' : 'Completed and seeding items from your clients will appear here.' }}
          </p>
        </div>

        <div v-else class="space-y-2">
          <div
            v-for="item in visibleQueueItems"
            :key="`${item.client_id}:${item.external_id}`"
            class="rounded-lg border bg-card p-3.5 text-xs space-y-2.5"
          >
            <div class="flex flex-wrap items-start justify-between gap-3">
              <div class="min-w-0 flex-1 space-y-1">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="font-medium text-foreground break-all">{{ item.title }}</span>
                  <Badge variant="secondary" class="text-[10px] capitalize" :class="statusBadgeClass(item.status)">
                    {{ item.status }}
                  </Badge>
                  <Badge
                    v-if="shouldShowTrackedBadge(item)"
                    variant="secondary"
                    class="text-[10px]"
                    :class="trackedStateClass(trackedForItem(item)!.state)"
                  >
                    {{ trackedStateLabel(trackedForItem(item)!.state) }}
                  </Badge>
                  <RouterLink
                    v-if="trackedForItem(item)?.media_item_id"
                    :to="`/media/${trackedForItem(item)!.media_item_id}`"
                    class="inline-flex items-center gap-1 text-[11px] text-primary hover:underline"
                  >
                    {{ trackedForItem(item)!.media_title || 'View Media' }}
                    <ExternalLink class="size-3" />
                  </RouterLink>
                  <Badge variant="outline" class="text-[10px]">{{ item.client_name }}</Badge>
                  <Badge v-if="item.category" variant="secondary" class="font-mono text-[10px]">
                    {{ item.category }}
                  </Badge>
                </div>
                <p v-if="item.error_message" class="flex items-center gap-1.5 text-destructive">
                  <TriangleAlert class="size-3.5 shrink-0" />
                  <span>{{ item.error_message }}</span>
                </p>
                <p
                  v-else-if="trackedForItem(item)?.status_message"
                  class="flex items-center gap-1.5 text-amber-300"
                >
                  <TriangleAlert class="size-3.5 shrink-0" />
                  <span>{{ trackedForItem(item)!.status_message }}</span>
                </p>
                <p v-else-if="item.mapped_output_path || item.remote_output_path" class="truncate font-mono text-[11px] text-muted-foreground">
                  {{ item.mapped_output_path || item.remote_output_path }}
                </p>
              </div>

              <div class="flex shrink-0 flex-wrap items-center gap-2">
                <div class="mr-2 text-right font-mono text-[11px] text-muted-foreground">
                  <div>{{ formatBytes(item.size_bytes - item.remaining_bytes) }} / {{ formatBytes(item.size_bytes) }}</div>
                  <div v-if="!isCompletedItem(item)">
                    {{ formatSpeed(item.download_speed_bps) }} · ETA {{ formatEta(item.eta_seconds) }}
                  </div>
                </div>
                <Button
                  v-if="canManageQueue && trackedForItem(item)?.state === 'needs_manual_import'"
                  size="sm"
                  variant="secondary"
                  class="h-10 text-xs sm:h-7 sm:text-[11px]"
                  @click="openManualImport(trackedForItem(item)!, item.mapped_output_path || item.remote_output_path)"
                >
                  <FolderInput class="size-3" />
                  Manual Import
                </Button>
                <Button
                  v-if="canManageQueue"
                  size="sm"
                  variant="outline"
                  class="h-10 text-xs sm:h-7 sm:text-[11px]"
                  :disabled="isBusy(`${item.client_id}:${item.external_id}`)"
                  title="Remove from client & blocklist release"
                  @click="openRemoveModal(item, { blocklist: true })"
                >
                  <Ban class="size-3" />
                  Blocklist
                </Button>
                <Button
                  v-if="canManageQueue"
                  size="icon"
                  variant="ghost"
                  class="size-10 sm:size-7 text-destructive hover:text-destructive"
                  :disabled="isBusy(`${item.client_id}:${item.external_id}`)"
                  title="Remove from queue"
                  :aria-label="`Remove ${item.title} from queue`"
                  @click="openRemoveModal(item, { blocklist: false })"
                >
                  <Trash2 class="size-3.5" />
                </Button>
              </div>
            </div>

            <div class="flex items-center gap-3">
              <div class="h-1.5 flex-1 overflow-hidden rounded-full bg-muted">
                <div
                  class="h-full transition-all duration-300"
                  :class="
                    item.status.toLowerCase() === 'failed'
                      ? 'bg-destructive'
                      : isCompletedItem(item)
                        ? 'bg-emerald-400'
                        : 'bg-primary'
                  "
                  :style="{ width: `${Math.min(100, Math.max(0, item.progress_pct))}%` }"
                />
              </div>
              <span class="w-11 text-right font-mono text-[11px] text-muted-foreground">
                {{ Math.round(item.progress_pct) }}%
              </span>
            </div>
          </div>
        </div>
      </template>

      <!-- Activity History Tab -->
      <template v-else-if="activeTab === 'history'">
        <div
          v-if="visibleHistory.length === 0"
          class="flex flex-col items-center justify-center rounded-lg border border-dashed py-14 text-center"
        >
          <History class="size-8 text-muted-foreground/50" />
          <p class="mt-2.5 text-sm font-medium">No activity history yet</p>
          <p class="mt-1 text-xs text-muted-foreground">
            Grabs, imports, upgrades, relocations, and failures will appear here as Marquee automates your library.
          </p>
        </div>

        <div v-else class="divide-y rounded-lg border bg-card text-xs">
          <div
            v-for="entry in visibleHistory"
            :key="entry.id"
            class="flex flex-wrap items-center justify-between gap-3 px-4 py-3"
          >
            <div class="min-w-0 flex-1 space-y-1">
              <div class="flex flex-wrap items-center gap-2">
                <Badge
                  variant="secondary"
                  class="text-[10px] uppercase"
                  :class="historyBadgeClass(entry.event_type)"
                >
                  {{ entry.event_type.replace('_', ' ') }}
                </Badge>
                <span class="break-all font-medium">{{ entry.source_title }}</span>
                <Badge v-if="entry.quality" variant="outline" class="text-[10px]">{{ entry.quality }}</Badge>
                <RouterLink
                  v-if="entry.media_item_id"
                  :to="`/media/${entry.media_item_id}`"
                  class="inline-flex items-center gap-1 text-primary hover:underline"
                >
                  {{ entry.media_title || 'View Media' }}
                  <ExternalLink class="size-3" />
                </RouterLink>
              </div>
              <p class="text-muted-foreground">
                <span v-if="entry.indexer_name">{{ entry.indexer_name }} · </span>
                <span v-if="entry.download_client_name">{{ entry.download_client_name }} · </span>
                <span>{{ formatRelativeDate(entry.created_at) }}</span>
              </p>
            </div>
            <div v-if="canManageQueue" class="flex shrink-0 items-center gap-1.5">
              <Button
                v-if="entry.media_item_id"
                size="sm"
                variant="outline"
                class="h-10 text-xs sm:h-7 sm:text-[11px]"
                :disabled="isBusy(entry.id)"
                @click="researchFromHistory(entry)"
              >
                <Search class="size-3" />
                Re-search
              </Button>
            </div>
          </div>
        </div>
      </template>

      <!-- Blocklist Tab -->
      <template v-else>
        <div
          v-if="visibleBlocklist.length === 0"
          class="flex flex-col items-center justify-center rounded-lg border border-dashed py-14 text-center"
        >
          <Ban class="size-8 text-muted-foreground/50" />
          <p class="mt-2.5 text-sm font-medium">Blocklist is empty</p>
          <p class="mt-1 text-xs text-muted-foreground">
            Rejected or failed releases you blocklist will appear here so they are skipped in future searches.
          </p>
        </div>

        <div v-else class="divide-y rounded-lg border bg-card text-xs">
          <div
            v-for="entry in visibleBlocklist"
            :key="entry.id"
            class="flex items-center justify-between gap-3 px-4 py-3"
          >
            <div class="min-w-0 flex-1 space-y-0.5">
              <div class="flex flex-wrap items-center gap-2">
                <span class="break-all font-medium">{{ entry.release_title }}</span>
                <Badge variant="outline" class="text-[10px] uppercase">{{ entry.protocol }}</Badge>
              </div>
              <p class="text-muted-foreground">
                {{ entry.reason }} · {{ formatRelativeDate(entry.created_at) }}
              </p>
            </div>
            <Button
              v-if="canManageQueue"
              size="sm"
              variant="ghost"
              class="h-10 sm:h-7 shrink-0 text-xs text-destructive hover:text-destructive"
              :disabled="isBusy(entry.id)"
              @click="openBlocklistDeleteModal(entry)"
            >
              Remove
            </Button>
          </div>
        </div>
      </template>
      <!-- Remove / Blocklist Queue Item Confirmation Modal -->
      <div
        v-if="removeModalTarget"
        role="dialog"
        aria-modal="true"
        :aria-label="removeModalBlocklist ? 'Remove and blocklist release' : 'Remove download from queue'"
        class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4 backdrop-blur-xs"
      >
        <Card class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden shadow-2xl">
          <CardHeader class="shrink-0 flex-row items-start justify-between gap-3 space-y-0 border-b">
            <div class="min-w-0">
              <CardTitle class="text-base text-destructive">
                {{ removeModalBlocklist ? 'Remove & Blocklist Release?' : 'Remove from Queue?' }}
              </CardTitle>
              <CardDescription class="break-all">{{ removeModalTarget.title }}</CardDescription>
            </div>
            <Button
              size="icon"
              variant="ghost"
              class="size-9 sm:size-8 shrink-0"
              aria-label="Close confirmation dialog"
              :disabled="removeModalSubmitting"
              @click="closeRemoveModal"
            >
              <X class="size-4" />
            </Button>
          </CardHeader>
          <CardContent class="flex-1 min-h-0 space-y-4 overflow-y-auto pt-4 text-xs">
            <div
              v-if="removeModalError"
              class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-destructive"
            >
              {{ removeModalError }}
            </div>
            <p class="text-muted-foreground">
              This will remove the transfer from <span class="font-medium text-foreground">{{ removeModalTarget.client_name }}</span>.
            </p>
            <label class="flex cursor-pointer items-center gap-2 text-sm">
              <input v-model="removeModalBlocklist" type="checkbox" class="size-4 accent-primary" />
              <span>Add release to Blocklist (prevent re-grabbing)</span>
            </label>
            <label class="flex cursor-pointer items-center gap-2 text-sm text-destructive">
              <input v-model="removeModalDeleteFiles" type="checkbox" class="size-4 accent-destructive" />
              <span>Also delete downloaded files from disk</span>
            </label>
          </CardContent>
          <div class="flex shrink-0 justify-end gap-2 border-t px-6 py-3">
            <Button
              size="sm"
              variant="ghost"
              class="min-h-10 sm:min-h-9"
              :disabled="removeModalSubmitting"
              @click="closeRemoveModal"
            >
              Cancel
            </Button>
            <Button
              size="sm"
              variant="destructive"
              class="min-h-10 sm:min-h-9"
              :disabled="removeModalSubmitting"
              @click="confirmRemoveQueueItem"
            >
              {{
                removeModalSubmitting
                  ? 'Removing…'
                  : removeModalBlocklist
                    ? 'Remove & Blocklist'
                    : 'Remove'
              }}
            </Button>
          </div>
        </Card>
      </div>

      <!-- Remove Blocklist Entry Confirmation Modal -->
      <div
        v-if="blocklistDeleteTarget"
        role="dialog"
        aria-modal="true"
        aria-label="Remove blocklist entry"
        class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4 backdrop-blur-xs"
      >
        <Card class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden shadow-2xl">
          <CardHeader class="shrink-0">
            <CardTitle class="text-base">Remove from Blocklist?</CardTitle>
            <CardDescription class="break-all">{{ blocklistDeleteTarget.release_title }}</CardDescription>
          </CardHeader>
          <CardContent class="text-xs text-muted-foreground">
            Removing this entry allows Marquee to grab this release again during future searches.
          </CardContent>
          <div class="flex shrink-0 justify-end gap-2 border-t px-6 py-3">
            <Button
              size="sm"
              variant="ghost"
              class="min-h-10 sm:min-h-9"
              :disabled="blocklistDeleteSubmitting"
              @click="blocklistDeleteTarget = null"
            >
              Cancel
            </Button>
            <Button
              size="sm"
              variant="destructive"
              class="min-h-10 sm:min-h-9"
              :disabled="blocklistDeleteSubmitting"
              @click="confirmRemoveBlocklistEntry"
            >
              {{ blocklistDeleteSubmitting ? 'Removing…' : 'Remove Entry' }}
            </Button>
          </div>
        </Card>
      </div>

      <!-- Manual Import Modal -->
      <div
        v-if="manualTarget"
        role="dialog"
        aria-modal="true"
        aria-label="Manual Import"
        class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4 backdrop-blur-xs"
      >
        <Card class="flex max-h-[90dvh] w-full max-w-lg flex-col overflow-hidden shadow-2xl">
          <CardHeader class="shrink-0 flex-row items-start justify-between gap-3 space-y-0 border-b">
            <div class="min-w-0">
              <CardTitle class="text-base">Manual Import</CardTitle>
              <CardDescription class="break-all">{{ manualTarget.release_title }}</CardDescription>
            </div>
            <Button
              size="icon"
              variant="ghost"
              class="size-9 sm:size-8 shrink-0"
              aria-label="Close manual import modal"
              :disabled="manualSubmitting"
              @click="closeManualImport"
            >
              <X class="size-4" />
            </Button>
          </CardHeader>
          <CardContent class="flex-1 min-h-0 space-y-4 overflow-y-auto pt-4 text-xs">
            <div
              v-if="manualError"
              class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-destructive"
            >
              {{ manualError }}
            </div>

            <!-- Target summary -->
            <div v-if="manualCandidates?.target_label" class="rounded-md border bg-muted/30 px-3 py-2 space-y-0.5">
              <div class="text-[11px] text-muted-foreground">Import Destination Target</div>
              <div class="font-medium text-foreground">{{ manualCandidates.target_label }}</div>
            </div>
            <div v-else class="space-y-1.5">
              <Label for="manual-version-target">Version Target ID</Label>
              <Input
                id="manual-version-target"
                v-model="manualVersionTargetId"
                class="h-10 sm:h-9 text-base sm:text-sm font-mono"
                placeholder="UUID of target library version"
              />
            </div>

            <!-- Discovered video candidates -->
            <div v-if="manualLoadingCandidates" class="text-muted-foreground">
              Scanning download folder for video files…
            </div>
            <div v-else-if="manualCandidates && manualCandidates.candidate_files.length > 0" class="space-y-1.5">
              <Label>Detected Video Files</Label>
              <div class="space-y-1.5 max-h-44 overflow-y-auto">
                <button
                  v-for="cand in manualCandidates.candidate_files"
                  :key="cand.path"
                  type="button"
                  class="flex w-full items-center justify-between gap-2 rounded-md border px-3 py-2 text-left transition-colors cursor-pointer"
                  :class="
                    manualSourcePath === cand.path
                      ? 'border-primary bg-primary/10 text-foreground'
                      : 'bg-background hover:bg-muted/40'
                  "
                  @click="manualSourcePath = cand.path"
                >
                  <span class="min-w-0 flex-1 break-all font-mono text-[11px]">{{ cand.filename }}</span>
                  <span class="shrink-0 font-mono text-[11px] text-muted-foreground">{{ formatBytes(cand.size_bytes) }}</span>
                </button>
              </div>
            </div>

            <div class="space-y-1.5">
              <Label for="manual-source-path">Source Video File Path</Label>
              <Input
                id="manual-source-path"
                v-model="manualSourcePath"
                class="h-10 sm:h-9 text-base sm:text-sm font-mono"
                placeholder="/data/torrents/Release/Movie.mkv"
              />
              <p class="text-[11px] text-muted-foreground">
                The destination folder and filename in your library are generated automatically from your Media Management naming template.
              </p>
            </div>

            <div class="grid gap-3" :class="manualCandidates?.episodes?.length ? 'sm:grid-cols-2' : 'grid-cols-1'">
              <div v-if="manualCandidates?.episodes?.length" class="space-y-1.5">
                <Label for="manual-episode-select">Episode</Label>
                <select
                  id="manual-episode-select"
                  v-model="manualEpisodeId"
                  class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                >
                  <option value="">Select episode…</option>
                  <option
                    v-for="ep in manualCandidates.episodes"
                    :key="ep.id"
                    :value="ep.id"
                  >
                    S{{ String(ep.season_number).padStart(2, '0') }}E{{ String(ep.episode_number).padStart(2, '0') }}{{ ep.title ? ` — ${ep.title}` : '' }}
                  </option>
                </select>
              </div>
              <div class="space-y-1.5">
                <Label for="manual-transfer-mode">Transfer Mode</Label>
                <select
                  id="manual-transfer-mode"
                  v-model="manualMode"
                  class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                >
                  <option value="hardlink_or_copy">Hardlink (fallback to Copy)</option>
                  <option value="move">Move</option>
                  <option value="copy">Copy</option>
                </select>
              </div>
            </div>
          </CardContent>
          <div class="flex shrink-0 justify-end gap-2 border-t px-6 py-3">
            <Button
              size="sm"
              variant="ghost"
              class="min-h-10 sm:min-h-9"
              :disabled="manualSubmitting"
              @click="closeManualImport"
            >
              Cancel
            </Button>
            <Button
              size="sm"
              class="min-h-10 sm:min-h-9"
              :disabled="manualSubmitting || !manualSourcePath.trim() || !manualVersionTargetId.trim()"
              @click="submitManualImport"
            >
              {{ manualSubmitting ? 'Importing…' : 'Import File' }}
            </Button>
          </div>
        </Card>
      </div>
  </div>
</template>

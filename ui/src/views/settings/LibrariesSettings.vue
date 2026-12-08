<script setup lang="ts">
import {
  ArrowRight,
  ChevronDown,
  ChevronRight,
  CircleCheck,
  Database,
  Folder,
  Layers,
  Library,
  Pencil,
  Play,
  Plus,
  Trash2,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { RouterLink } from 'vue-router'
import LibraryFormModal, { type LibraryModalRootFolder } from '@/components/LibraryFormModal.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'
import type { QualityProfileOption } from '@/lib/search'
import { useShellStore } from '@/stores/shell'

const { t } = useI18n()

interface RootFolderHealth {
  exists: boolean
  is_dir?: boolean
  readable: boolean
  writable: boolean
  free_bytes: number | null
  total_bytes: number | null
  device_id: number | null
}

interface RootFolderItem {
  id: string
  path: string
  is_default: boolean
  health: RootFolderHealth
}

interface LibraryItem {
  id: string
  name: string
  media_type: string
  default_tier: string
  default_quality_profile_id: string | null
  default_quality_profile_name: string | null
  default_monitor_preset: string
  default_minimum_availability: string
  default_use_season_folders: boolean
  monitor_on_scan: boolean
  default_tags: string[]
  enabled: boolean
  item_count: number
  total_size_bytes: number
  root_folders: RootFolderItem[]
}

interface VirtualLibraryRules {
  resolution?: string | null
  hdr_format?: string | null
  quality_profile_id?: string | null
  language?: string | null
  genre?: string | null
  content_rating?: string | null
  tags?: string[]
  status?: string | null
  library_ids?: string[]
}

interface VirtualLibraryItem {
  id: string
  name: string
  media_type: string
  rules: VirtualLibraryRules
  enabled: boolean
}

interface ScanJobStatus {
  job_id: string
  library_id: string | null
  library_name: string
  status: string
  processed: number
  total: number
  current_title?: string | null
  error?: string | null
}

type ConfirmDeleteTarget =
  | { kind: 'library'; item: LibraryItem }
  | { kind: 'virtual'; item: VirtualLibraryItem }
  | { kind: 'root_folder'; libraryId: string; rf: RootFolderItem }

const languageOptions = computed(() => [
  { value: '', label: t('settingsLibraries.languages.any') },
  { value: 'en', label: t('settingsLibraries.languages.en') },
  { value: 'es', label: t('settingsLibraries.languages.es') },
  { value: 'ja', label: t('settingsLibraries.languages.ja') },
  { value: 'ko', label: t('settingsLibraries.languages.ko') },
  { value: 'fr', label: t('settingsLibraries.languages.fr') },
  { value: 'de', label: t('settingsLibraries.languages.de') },
  { value: 'it', label: t('settingsLibraries.languages.it') },
  { value: 'pt', label: t('settingsLibraries.languages.pt') },
  { value: 'zh', label: t('settingsLibraries.languages.zh') },
  { value: 'hi', label: t('settingsLibraries.languages.hi') },
  { value: 'ru', label: t('settingsLibraries.languages.ru') },
])

const libraries = ref<LibraryItem[]>([])
const virtualLibraries = ref<VirtualLibraryItem[]>([])
const profiles = ref<QualityProfileOption[]>([])
const tmdbConfigured = ref(true)
const activeScanJobs = ref<ScanJobStatus[]>([])
const trackedScanJobIds = ref<Set<string>>(new Set())
let scanPollTimer: ReturnType<typeof setInterval> | null = null

// Unified Add / Edit Virtual Library modal state
const vlModalMode = ref<'create' | 'edit' | null>(null)
const editingVlId = ref<string | null>(null)
const vlName = ref('')
const vlMediaType = ref('any')
const vlResolution = ref('')
const vlHdr = ref('')
const vlProfileId = ref('')
const vlLanguage = ref('')
const vlGenre = ref('')
const vlRating = ref('')
const vlTags = ref('')
const vlStatus = ref('')
const vlLibraryIds = ref<string[]>([])
const vlEnabled = ref(true)
const vlOpenSources = ref(false)
const vlOpenQuality = ref(true)
const vlOpenMeta = ref(false)
const togglingVlId = ref<string | null>(null)
const savingVl = ref(false)
const vlError = ref<string | null>(null)

// Unified Add / Edit Library modal state (shared LibraryFormModal)
const modalMode = ref<'create' | 'edit' | null>(null)
const editingLibId = ref<string | null>(null)
const modalError = ref<string | null>(null)

// Confirm Delete modal state
const confirmTarget = ref<ConfirmDeleteTarget | null>(null)
const deletingConfirm = ref(false)

const scanningId = ref<string | null>(null)
const scanningAll = ref(false)
const togglingLibId = ref<string | null>(null)
const settingDefaultRfId = ref<string | null>(null)
const notice = ref<string | null>(null)
const error = ref<string | null>(null)

const editingLibrary = computed(
  () => libraries.value.find((l) => l.id === editingLibId.value) ?? null,
)

const vlSourcesSummary = computed(() =>
  vlLibraryIds.value.length === 0
    ? t('settingsLibraries.allPhysicalLibraries')
    : t('settingsLibraries.librariesSelected', { count: vlLibraryIds.value.length }),
)

const compatibleVlProfiles = computed(() =>
  profiles.value.filter(
    (p) => vlMediaType.value === 'any' || p.media_type === 'any' || p.media_type === vlMediaType.value,
  ),
)

const vlQualitySummary = computed(() => {
  const parts: string[] = []
  if (vlResolution.value) parts.push(vlResolution.value)
  if (vlHdr.value) parts.push(vlHdr.value === 'any_hdr' ? t('settingsLibraries.anyHdr') : vlHdr.value)
  if (vlProfileId.value) {
    const name = profiles.value.find((p) => p.id === vlProfileId.value)?.name
    if (name) parts.push(name)
  }
  if (vlStatus.value) parts.push(vlStatus.value.replace('_', ' '))
  return parts.length > 0 ? parts.join(' · ') : t('settingsLibraries.noQualityFilters')
})

const vlMetaSummary = computed(() => {
  const parts: string[] = []
  if (vlLanguage.value) {
    const label = languageOptions.value.find((l) => l.value === vlLanguage.value)?.label ?? vlLanguage.value
    parts.push(label)
  }
  if (vlGenre.value.trim()) parts.push(vlGenre.value.trim())
  if (vlRating.value.trim()) parts.push(vlRating.value.trim())
  for (const tag of vlTags.value
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)) {
    parts.push(`#${tag}`)
  }
  return parts.length > 0 ? parts.join(' · ') : t('settingsLibraries.noMetaFilters')
})

const runningScans = computed(() =>
  activeScanJobs.value.filter((j) => j.status === 'running' || j.status === 'queued'),
)

function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || bytes < 0) return ''
  const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB']
  let v = bytes
  let idx = 0
  while (v >= 1024 && idx < units.length - 1) {
    v /= 1024
    idx += 1
  }
  return `${v >= 100 ? v.toFixed(0) : v.toFixed(1)} ${units[idx]}`
}

function folderUsedPercent(health: RootFolderHealth): number | null {
  if (health.free_bytes == null || health.total_bytes == null || health.total_bytes <= 0) return null
  const used = Math.max(0, health.total_bytes - health.free_bytes)
  return Math.min(100, Math.round((used / health.total_bytes) * 100))
}

function folderStatus(health: RootFolderHealth): {
  label: string
  variant: 'success' | 'outline' | 'destructive'
  badgeClass: string
  barClass: string
} {
  if (!health.exists || !health.readable) {
    return {
      label: t('settingsLibraries.statusMissing'),
      variant: 'destructive',
      badgeClass: '',
      barClass: 'bg-destructive',
    }
  }
  if (!health.writable) {
    return {
      label: t('settingsLibraries.statusReadOnly'),
      variant: 'outline',
      badgeClass: 'border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-300',
      barClass: 'bg-amber-400',
    }
  }
  const pct = folderUsedPercent(health)
  if (pct != null && pct >= 90) {
    return {
      label: t('settingsLibraries.statusLowSpace'),
      variant: 'outline',
      badgeClass: 'border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-300',
      barClass: 'bg-amber-400',
    }
  }
  return {
    label: t('settingsLibraries.statusOk'),
    variant: 'success',
    badgeClass: '',
    barClass: 'bg-emerald-400',
  }
}

async function pollScanStatus() {
  try {
    const jobs = await apiFetch<ScanJobStatus[]>('/api/v1/libraries/scan/status')
    const hadRunning = runningScans.value.length > 0
    activeScanJobs.value = jobs

    // Check tracked jobs for terminal failure or completion even if the scan finished
    // before the first poll tick returned.
    let trackedFinished = false
    let trackedFailed = false
    for (const jobId of Array.from(trackedScanJobIds.value)) {
      const job = jobs.find((j) => j.job_id === jobId)
      if (!job) continue
      if (job.status === 'failed') {
        trackedScanJobIds.value.delete(jobId)
        trackedFinished = true
        trackedFailed = true
        notice.value = null
        error.value = job.error
          ? t('settingsLibraries.scanFailedWithError', { error: job.error })
          : t('settingsLibraries.scanFailedForLibrary', { name: job.library_name })
      } else if (job.status === 'completed') {
        trackedScanJobIds.value.delete(jobId)
        trackedFinished = true
      }
    }

    const stillRunning = jobs.some((j) => j.status === 'running' || j.status === 'queued')
    if (!stillRunning) {
      stopScanPolling()
      if (hadRunning || trackedFinished) {
        if (!trackedFailed && notice.value) {
          notice.value = t('settingsLibraries.scanCompleted')
        }
        await load()
      }
    }
  } catch {
    // Non-fatal background poll
  }
}

function startScanPolling() {
  if (scanPollTimer) return
  void pollScanStatus()
  scanPollTimer = setInterval(() => {
    void pollScanStatus()
  }, 2000)
}

function stopScanPolling() {
  if (scanPollTimer) {
    clearInterval(scanPollTimer)
    scanPollTimer = null
  }
}

async function load() {
  const shell = useShellStore()
  error.value = null
  try {
    const [libs, vlibs, meta, profs] = await Promise.all([
      apiFetch<LibraryItem[]>('/api/v1/libraries'),
      apiFetch<VirtualLibraryItem[]>('/api/v1/libraries/virtual'),
      apiFetch<{ tmdb_configured: boolean }>('/api/v1/settings/metadata'),
      apiFetch<QualityProfileOption[]>('/api/v1/quality/profiles'),
    ])
    libraries.value = libs
    virtualLibraries.value = vlibs
    shell.libraries = libs
      .filter((l) => l.enabled)
      .map((l) => ({ id: l.id, name: l.name, media_type: l.media_type }))
    shell.virtualLibraries = vlibs
      .filter((v) => v.enabled)
      .map((v) => ({ id: v.id, name: v.name, media_type: v.media_type, enabled: v.enabled }))
    tmdbConfigured.value = meta.tmdb_configured
    profiles.value = profs
  } catch (err) {
    error.value = formatApiError(err, t('settingsLibraries.loadFailed'))
  }
}

function openCreateVlModal() {
  vlModalMode.value = 'create'
  editingVlId.value = null
  vlName.value = ''
  vlMediaType.value = 'movies'
  vlResolution.value = ''
  vlHdr.value = ''
  vlProfileId.value = ''
  vlLanguage.value = ''
  vlGenre.value = ''
  vlRating.value = ''
  vlTags.value = ''
  vlStatus.value = ''
  vlLibraryIds.value = []
  vlEnabled.value = true
  vlOpenSources.value = false
  vlOpenQuality.value = true
  vlOpenMeta.value = false
  vlError.value = null
}

function openEditVlModal(vl: VirtualLibraryItem) {
  vlModalMode.value = 'edit'
  editingVlId.value = vl.id
  vlName.value = vl.name
  vlMediaType.value = vl.media_type || 'any'
  vlResolution.value = vl.rules.resolution ?? ''
  vlHdr.value = vl.rules.hdr_format ?? ''
  vlProfileId.value = vl.rules.quality_profile_id ?? ''
  vlLanguage.value = vl.rules.language ?? ''
  vlGenre.value = vl.rules.genre ?? ''
  vlRating.value = vl.rules.content_rating ?? ''
  vlTags.value = (vl.rules.tags ?? []).join(', ')
  vlStatus.value = vl.rules.status ?? ''
  vlLibraryIds.value = [...(vl.rules.library_ids ?? [])]
  vlEnabled.value = vl.enabled
  vlOpenSources.value = (vl.rules.library_ids ?? []).length > 0
  vlOpenQuality.value = true
  vlOpenMeta.value = Boolean(
    vl.rules.language ||
      vl.rules.genre ||
      vl.rules.content_rating ||
      (vl.rules.tags ?? []).length > 0,
  )
  vlError.value = null
}

function toggleVlLibraryId(libraryId: string) {
  const idx = vlLibraryIds.value.indexOf(libraryId)
  if (idx >= 0) {
    vlLibraryIds.value = vlLibraryIds.value.filter((id) => id !== libraryId)
  } else {
    vlLibraryIds.value = [...vlLibraryIds.value, libraryId]
  }
}

function closeVlModal() {
  vlModalMode.value = null
  editingVlId.value = null
  vlError.value = null
}

function summarizeVlRules(vl: VirtualLibraryItem): string[] {
  const pills: string[] = []
  if (vl.rules.resolution) pills.push(vl.rules.resolution)
  if (vl.rules.hdr_format) {
    pills.push(vl.rules.hdr_format === 'any_hdr' ? t('settingsLibraries.anyHdr') : vl.rules.hdr_format)
  }
  if (vl.rules.quality_profile_id) {
    const pName = profiles.value.find((p) => p.id === vl.rules.quality_profile_id)?.name
    if (pName) pills.push(pName)
  }
  if (vl.rules.language) {
    const lang = languageOptions.value.find((l) => l.value === vl.rules.language)?.label ?? vl.rules.language
    pills.push(lang)
  }
  if (vl.rules.genre) pills.push(vl.rules.genre)
  if (vl.rules.content_rating) pills.push(vl.rules.content_rating)
  if (vl.rules.status) pills.push(vl.rules.status.replace('_', ' '))
  for (const libId of vl.rules.library_ids ?? []) {
    const libName = libraries.value.find((l) => l.id === libId)?.name
    pills.push(t('settingsLibraries.libraryRulePill', { name: libName ?? libId }))
  }
  for (const tag of vl.rules.tags ?? []) pills.push(`#${tag}`)
  return pills
}

async function submitVlModal() {
  const name = vlName.value.trim()
  if (!name) {
    vlError.value = t('settingsLibraries.vlNameRequired')
    return
  }
  savingVl.value = true
  vlError.value = null
  notice.value = null
  try {
    const payload = {
      name,
      media_type: vlMediaType.value,
      enabled: vlEnabled.value,
      rules: {
        resolution: vlResolution.value || undefined,
        hdr_format: vlHdr.value || undefined,
        quality_profile_id: vlProfileId.value || undefined,
        language: vlLanguage.value || undefined,
        genre: vlGenre.value.trim() || undefined,
        content_rating: vlRating.value.trim() || undefined,
        tags: vlTags.value
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean),
        status: vlStatus.value || undefined,
        library_ids: [...vlLibraryIds.value],
      },
    }

    if (vlModalMode.value === 'create') {
      await apiFetch('/api/v1/libraries/virtual', {
        method: 'POST',
        body: JSON.stringify(payload),
      })
      notice.value = t('settingsLibraries.vlCreated', { name })
    } else if (vlModalMode.value === 'edit' && editingVlId.value) {
      await apiFetch(`/api/v1/libraries/virtual/${editingVlId.value}`, {
        method: 'PATCH',
        body: JSON.stringify(payload),
      })
      notice.value = t('settingsLibraries.vlUpdated', { name })
    }
    closeVlModal()
    await load()
  } catch (err) {
    vlError.value = formatApiError(err, t('settingsLibraries.vlSaveFailed'))
  } finally {
    savingVl.value = false
  }
}

async function toggleVirtualLibraryEnabled(vl: VirtualLibraryItem) {
  togglingVlId.value = vl.id
  error.value = null
  notice.value = null
  try {
    const nextEnabled = !vl.enabled
    await apiFetch(`/api/v1/libraries/virtual/${vl.id}`, {
      method: 'PATCH',
      body: JSON.stringify({
        name: vl.name,
        media_type: vl.media_type,
        enabled: nextEnabled,
        rules: vl.rules,
      }),
    })
    notice.value = nextEnabled
      ? t('settingsLibraries.vlEnabled', { name: vl.name })
      : t('settingsLibraries.vlDisabled', { name: vl.name })
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsLibraries.vlUpdateFailed'))
  } finally {
    togglingVlId.value = null
  }
}

async function toggleLibraryEnabled(lib: LibraryItem) {
  togglingLibId.value = lib.id
  error.value = null
  notice.value = null
  try {
    const nextEnabled = !lib.enabled
    await apiFetch(`/api/v1/libraries/${lib.id}`, {
      method: 'PATCH',
      body: JSON.stringify({ enabled: nextEnabled }),
    })
    notice.value = nextEnabled
      ? t('settingsLibraries.libEnabled', { name: lib.name })
      : t('settingsLibraries.libDisabled', { name: lib.name })
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsLibraries.libUpdateFailed'))
  } finally {
    togglingLibId.value = null
  }
}

async function setDefaultRootFolder(libraryId: string, rfId: string) {
  settingDefaultRfId.value = rfId
  error.value = null
  modalError.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/libraries/${libraryId}/root-folders/${rfId}`, {
      method: 'PATCH',
      body: JSON.stringify({ is_default: true }),
    })
    notice.value = t('settingsLibraries.defaultFolderUpdated')
    await load()
  } catch (err) {
    const msg = formatApiError(err, t('settingsLibraries.defaultFolderUpdateFailed'))
    if (modalMode.value) modalError.value = msg
    else error.value = msg
  } finally {
    settingDefaultRfId.value = null
  }
}

function requestDelete(target: ConfirmDeleteTarget) {
  confirmTarget.value = target
}

function closeConfirm() {
  if (deletingConfirm.value) return
  confirmTarget.value = null
}

async function executeConfirmDelete() {
  const target = confirmTarget.value
  if (!target) return
  deletingConfirm.value = true
  error.value = null
  modalError.value = null
  notice.value = null
  try {
    if (target.kind === 'library') {
      await apiFetch(`/api/v1/libraries/${target.item.id}`, { method: 'DELETE' })
      notice.value = t('settingsLibraries.libDeleted', { name: target.item.name })
    } else if (target.kind === 'virtual') {
      await apiFetch(`/api/v1/libraries/virtual/${target.item.id}`, { method: 'DELETE' })
      notice.value = t('settingsLibraries.vlDeleted', { name: target.item.name })
    } else if (target.kind === 'root_folder') {
      await apiFetch(`/api/v1/libraries/${target.libraryId}/root-folders/${target.rf.id}`, {
        method: 'DELETE',
      })
      notice.value = t('settingsLibraries.rfRemoved', { path: target.rf.path })
    }
    confirmTarget.value = null
    await load()
  } catch (err) {
    const msg = formatApiError(err, t('settingsLibraries.deleteFailed'))
    if (target.kind === 'root_folder') modalError.value = msg
    else error.value = msg
    confirmTarget.value = null
  } finally {
    deletingConfirm.value = false
  }
}

onMounted(async () => {
  await load()
  await pollScanStatus()
  if (runningScans.value.length > 0) startScanPolling()
})

onUnmounted(() => {
  stopScanPolling()
})

function openCreateModal() {
  modalMode.value = 'create'
  editingLibId.value = null
  modalError.value = null
}

function openEditModal(lib: LibraryItem) {
  modalMode.value = 'edit'
  editingLibId.value = lib.id
  modalError.value = null
}

function closeModal() {
  modalMode.value = null
  editingLibId.value = null
  modalError.value = null
}

async function onLibraryModalSaved(payload: { message: string }) {
  notice.value = payload.message
  await load()
}

function onRequestDeleteRootFolder(libraryId: string, rf: LibraryModalRootFolder) {
  const lib = libraries.value.find((l) => l.id === libraryId)
  const fullRf = lib?.root_folders.find((r) => r.id === rf.id)
  if (fullRf) {
    requestDelete({ kind: 'root_folder', libraryId, rf: fullRf })
  }
}

async function scanLibrary(lib: LibraryItem) {
  error.value = null
  notice.value = null
  scanningId.value = lib.id
  try {
    const res = await apiFetch<{ job_id: string; status: string }>(
      `/api/v1/libraries/${lib.id}/scan?background=true`,
      { method: 'POST' },
    )
    if (res?.job_id) trackedScanJobIds.value.add(res.job_id)
    notice.value = t('settingsLibraries.scanStartedFor', { name: lib.name })
    startScanPolling()
  } catch (err) {
    error.value = formatApiError(err, t('settingsLibraries.scanFailed'))
  } finally {
    scanningId.value = null
  }
}

async function scanAllLibraries() {
  error.value = null
  notice.value = null
  scanningAll.value = true
  try {
    const res = await apiFetch<{ job_id: string; status: string }>(
      '/api/v1/libraries/scan-all?background=true',
      { method: 'POST' },
    )
    if (res?.job_id) trackedScanJobIds.value.add(res.job_id)
    notice.value = t('settingsLibraries.scanAllStarted')
    startScanPolling()
  } catch (err) {
    error.value = formatApiError(err, t('settingsLibraries.scanAllFailed'))
  } finally {
    scanningAll.value = false
  }
}
</script>

<template>
  <div class="space-y-6">
    <div
      v-if="notice"
      role="status"
      class="flex items-start gap-2 rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-300"
    >
      <CircleCheck class="mt-0.5 size-4 shrink-0" />
      <span class="min-w-0 flex-1 wrap-anywhere">{{ notice }}</span>
    </div>
    <div
      v-if="error"
      role="alert"
      class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive wrap-anywhere"
    >
      {{ error }}
    </div>

    <!-- Active Scan Progress Banner -->
    <div
      v-if="runningScans.length > 0"
      class="space-y-2 rounded-md border border-sky-500/40 bg-sky-500/10 px-4 py-3 text-xs text-sky-800 dark:text-sky-200"
    >
      <div
        v-for="job in runningScans"
        :key="job.job_id"
        class="flex flex-col gap-1 sm:flex-row sm:items-center sm:justify-between sm:gap-2"
      >
        <div class="flex min-w-0 flex-1 items-center gap-2 font-medium">
          <span class="inline-block size-2 shrink-0 rounded-full bg-sky-500 dark:bg-sky-400 animate-pulse" />
          <span class="min-w-0 truncate">
            {{ t('settingsLibraries.scanningLibrary', { name: job.library_name }) }}<span v-if="job.current_title"> — {{ job.current_title }}</span>…
          </span>
        </div>
        <span class="shrink-0 font-mono tabular-nums text-sky-700 dark:text-sky-300">
          {{
            job.total > 0
              ? t('settingsLibraries.scanProgressRatio', { processed: job.processed, total: job.total })
              : t('settingsLibraries.scanProgressCount', { processed: job.processed })
          }}
        </span>
      </div>
    </div>

    <!-- TMDB Callout (when not yet configured) -->
    <div
      v-if="!tmdbConfigured"
      class="flex flex-col gap-3 rounded-md border border-amber-500/40 bg-amber-500/10 px-4 py-3 text-sm sm:flex-row sm:items-center sm:justify-between"
    >
      <div class="flex min-w-0 flex-1 items-start gap-2.5 sm:items-center">
        <Database class="mt-0.5 size-4 shrink-0 text-amber-700 dark:text-amber-300 sm:mt-0" />
        <p class="min-w-0 text-xs text-amber-800 dark:text-amber-200">
          <span class="font-medium">{{ t('settingsLibraries.tmdbNotConfiguredTitle') }}</span>
          {{ t('settingsLibraries.tmdbNotConfiguredPrefix') }}
          <span class="font-medium">{{ t('settingsLibraries.tmdbNotConfiguredPath') }}</span>
          {{ t('settingsLibraries.tmdbNotConfiguredSuffix') }}
        </p>
      </div>
      <Button as-child size="sm" variant="outline" class="h-10 sm:h-8 shrink-0 self-start sm:self-auto">
        <RouterLink to="/settings/metadata">
          {{ t('settingsLibraries.configureMetadata') }}
          <ArrowRight class="size-3.5" />
        </RouterLink>
      </Button>
    </div>

    <!-- Configured Libraries -->
    <Card>
      <CardHeader class="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-start sm:justify-between space-y-0">
        <div class="min-w-0">
          <CardTitle class="flex items-center gap-2">
            <Library class="size-4 shrink-0" />
            {{ t('settingsLibraries.librariesTitle', { count: libraries.length }) }}
          </CardTitle>
          <CardDescription>
            {{ t('settingsLibraries.librariesDesc') }}
          </CardDescription>
        </div>
        <div class="flex flex-wrap items-center gap-2 shrink-0">
          <Button
            v-if="libraries.length > 0"
            size="sm"
            variant="outline"
            class="h-10 sm:h-8"
            :disabled="scanningAll"
            @click="scanAllLibraries"
          >
            <Play class="size-3.5" />
            {{ scanningAll ? t('settingsLibraries.starting') : t('settingsLibraries.scanAll') }}
          </Button>
          <Button size="sm" class="h-10 sm:h-8" @click="openCreateModal">
            <Plus class="size-3.5" />
            {{ t('settingsLibraries.addLibrary') }}
          </Button>
        </div>
      </CardHeader>

      <CardContent>
        <div v-if="libraries.length > 0" class="divide-y rounded-md border">
          <div
            v-for="lib in libraries"
            :key="lib.id"
            class="space-y-3 p-3.5"
            :class="{ 'opacity-65': !lib.enabled }"
          >
            <div class="flex flex-col gap-3 lg:flex-row lg:items-start lg:justify-between">
              <div class="min-w-0 flex-1 space-y-1.5">
                <div class="text-sm font-medium leading-snug text-foreground wrap-anywhere">
                  {{ lib.name }}
                </div>
                <div class="flex flex-wrap items-center gap-1.5">
                  <Badge variant="secondary" class="text-[10px] uppercase">{{ lib.media_type }}</Badge>
                  <Badge
                    v-if="!lib.enabled"
                    variant="outline"
                    class="text-[10px] uppercase text-muted-foreground"
                  >
                    {{ t('settingsLibraries.disabledBadge') }}
                  </Badge>
                  <Badge variant="outline" class="text-[10px] tabular-nums text-muted-foreground">
                    {{ t('settingsLibraries.itemCount', { count: lib.item_count }) }}
                    <template v-if="lib.total_size_bytes > 0">
                      · {{ formatBytes(lib.total_size_bytes) }}
                    </template>
                  </Badge>
                  <Badge variant="outline" class="max-w-full truncate text-[10px]">
                    {{
                      lib.default_quality_profile_name
                        ? t('settingsLibraries.defaultProfileBadge', { name: lib.default_quality_profile_name })
                        : t('settingsLibraries.matchOnScanBadge')
                    }}
                  </Badge>
                  <Badge
                    :variant="lib.monitor_on_scan ? 'success' : 'outline'"
                    class="text-[10px]"
                  >
                    {{ lib.monitor_on_scan ? t('settingsLibraries.monitorOnScan') : t('settingsLibraries.unmonitoredOnScan') }}
                  </Badge>
                  <Badge
                    v-for="tag in lib.default_tags ?? []"
                    :key="tag"
                    variant="secondary"
                    class="max-w-full truncate text-[10px]"
                  >
                    #{{ tag }}
                  </Badge>
                </div>
              </div>

              <div class="flex flex-wrap items-center gap-2 lg:shrink-0">
                <Button
                  size="sm"
                  variant="outline"
                  class="h-10 sm:h-8"
                  :disabled="scanningId === lib.id || lib.root_folders.length === 0"
                  @click="scanLibrary(lib)"
                >
                  <Play class="size-3.5" />
                  {{ scanningId === lib.id ? t('settingsLibraries.scanning') : t('settingsLibraries.scan') }}
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  class="h-10 sm:h-8"
                  :disabled="togglingLibId === lib.id"
                  @click="toggleLibraryEnabled(lib)"
                >
                  {{ lib.enabled ? t('settingsLibraries.disable') : t('settingsLibraries.enable') }}
                </Button>
                <Button size="sm" variant="outline" class="h-10 sm:h-8" @click="openEditModal(lib)">
                  <Pencil class="size-3.5" />
                  {{ t('common.edit') }}
                </Button>
                <Button
                  size="icon"
                  variant="ghost"
                  class="size-10 sm:size-8"
                  :aria-label="t('settingsLibraries.deleteLibraryAria')"
                  :title="t('settingsLibraries.deleteLibraryAria')"
                  @click="requestDelete({ kind: 'library', item: lib })"
                >
                  <Trash2 class="size-4 text-destructive" />
                </Button>
              </div>
            </div>

            <div class="space-y-1.5">
              <div
                v-for="rf in lib.root_folders"
                :key="rf.id"
                class="space-y-2 rounded-md border bg-muted/20 px-3 py-2.5"
              >
                <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
                  <div class="flex min-w-0 flex-1 items-start gap-2 font-mono text-xs text-muted-foreground">
                    <Folder class="mt-0.5 size-3.5 shrink-0 opacity-70" />
                    <span class="min-w-0 flex-1 break-all text-foreground">{{ rf.path }}</span>
                  </div>

                  <div class="flex flex-wrap items-center gap-2 sm:shrink-0">
                    <Badge
                      v-if="rf.is_default"
                      variant="outline"
                      class="shrink-0 border-sky-500/40 bg-sky-500/10 font-sans text-[10px] text-sky-700 dark:text-sky-300"
                    >
                      {{ t('settingsLibraries.defaultBadge') }}
                    </Badge>
                    <Badge
                      :variant="folderStatus(rf.health).variant"
                      :class="['shrink-0 font-sans text-[10px]', folderStatus(rf.health).badgeClass]"
                    >
                      {{ folderStatus(rf.health).label }}
                    </Badge>
                    <span
                      v-if="rf.health.free_bytes != null && rf.health.total_bytes != null"
                      class="font-mono text-[11px] tabular-nums text-muted-foreground"
                    >
                      {{ t('settingsLibraries.freeOfTotal', { free: formatBytes(rf.health.free_bytes), total: formatBytes(rf.health.total_bytes) }) }}
                    </span>
                    <Button
                      v-if="!rf.is_default && lib.root_folders.length > 1"
                      size="sm"
                      variant="outline"
                      class="h-9 px-2.5 text-xs sm:h-6 sm:px-2 sm:text-[10px]"
                      :disabled="settingDefaultRfId === rf.id"
                      @click="setDefaultRootFolder(lib.id, rf.id)"
                    >
                      {{ t('settingsLibraries.setDefault') }}
                    </Button>
                  </div>
                </div>

                <div
                  v-if="folderUsedPercent(rf.health) != null"
                  class="h-1 w-full overflow-hidden rounded-full bg-secondary"
                >
                  <div
                    class="h-full rounded-full transition-all"
                    :class="folderStatus(rf.health).barClass"
                    :style="{ width: `${folderUsedPercent(rf.health)}%` }"
                  />
                </div>
              </div>
              <p v-if="lib.root_folders.length === 0" class="text-xs text-amber-700 dark:text-amber-400">
                {{ t('settingsLibraries.noFoldersHint') }}
              </p>
            </div>
          </div>
        </div>

        <div
          v-else
          class="flex flex-col items-center justify-center rounded-lg border border-dashed p-8 text-center"
        >
          <Library class="size-8 text-muted-foreground/50" />
          <p class="mt-2 text-sm font-medium">{{ t('settingsLibraries.emptyLibrariesTitle') }}</p>
          <p class="mt-1 max-w-sm text-xs text-muted-foreground">
            {{ t('settingsLibraries.emptyLibrariesDesc') }}
          </p>
          <Button size="sm" class="mt-4" @click="openCreateModal">
            <Plus class="size-3.5" />
            {{ t('settingsLibraries.addFirstLibrary') }}
          </Button>
        </div>
      </CardContent>
    </Card>

    <!-- Virtual Libraries -->
    <Card>
      <CardHeader class="flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-start sm:justify-between space-y-0">
        <div class="min-w-0">
          <CardTitle class="flex items-center gap-2">
            <Layers class="size-4 shrink-0" />
            {{ t('settingsLibraries.virtualLibrariesTitle', { count: virtualLibraries.length }) }}
          </CardTitle>
          <CardDescription>
            {{ t('settingsLibraries.virtualLibrariesDesc') }}
          </CardDescription>
        </div>
        <Button size="sm" variant="outline" class="h-10 sm:h-8 shrink-0 self-start sm:self-auto" @click="openCreateVlModal">
          <Plus class="size-3.5" />
          {{ t('settingsLibraries.addVirtualLibrary') }}
        </Button>
      </CardHeader>

      <CardContent>
        <div v-if="virtualLibraries.length > 0" class="divide-y rounded-md border">
          <div
            v-for="vl in virtualLibraries"
            :key="vl.id"
            class="flex flex-col gap-3 p-3.5 lg:flex-row lg:items-center lg:justify-between"
            :class="{ 'opacity-65': !vl.enabled }"
          >
            <div class="min-w-0 flex-1 space-y-1.5">
              <div class="text-sm font-medium leading-snug text-foreground wrap-anywhere">
                {{ vl.name }}
              </div>
              <div class="flex flex-wrap items-center gap-1.5">
                <Badge variant="secondary" class="text-[10px] uppercase">{{ vl.media_type }}</Badge>
                <Badge
                  v-if="!vl.enabled"
                  variant="outline"
                  class="text-[10px] uppercase text-muted-foreground"
                >
                  {{ t('settingsLibraries.disabledBadge') }}
                </Badge>
                <Badge
                  v-for="pill in summarizeVlRules(vl)"
                  :key="pill"
                  variant="outline"
                  class="h-auto max-w-full whitespace-normal py-0.5 text-left text-[10px] wrap-anywhere"
                >
                  {{ pill }}
                </Badge>
                <span v-if="summarizeVlRules(vl).length === 0" class="text-xs text-muted-foreground">
                  {{ t('settingsLibraries.matchesAll', { type: vl.media_type === 'any' ? t('settingsLibraries.mediaWord') : vl.media_type }) }}
                </span>
              </div>
            </div>

            <div class="flex flex-wrap items-center gap-2 border-t border-border/60 pt-3 lg:shrink-0 lg:border-t-0 lg:pt-0">
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="togglingVlId === vl.id"
                @click="toggleVirtualLibraryEnabled(vl)"
              >
                {{ vl.enabled ? t('settingsLibraries.disable') : t('settingsLibraries.enable') }}
              </Button>
              <Button size="sm" variant="outline" class="h-10 sm:h-8" @click="openEditVlModal(vl)">
                <Pencil class="size-3.5" />
                {{ t('common.edit') }}
              </Button>
              <Button
                size="icon"
                variant="ghost"
                class="size-10 sm:size-8"
                :aria-label="t('settingsLibraries.deleteVlAria')"
                :title="t('settingsLibraries.deleteVlAria')"
                @click="requestDelete({ kind: 'virtual', item: vl })"
              >
                <Trash2 class="size-4 text-destructive" />
              </Button>
            </div>
          </div>
        </div>

        <p v-else class="rounded-lg border border-dashed p-6 text-center text-xs text-muted-foreground">
          {{ t('settingsLibraries.emptyVlPrefix') }}
          <span class="font-medium text-foreground">{{ t('settingsLibraries.emptyVlExample1') }}</span>
          {{ t('settingsLibraries.emptyVlOr') }}
          <span class="font-medium text-foreground">{{ t('settingsLibraries.emptyVlExample2') }}</span>
          {{ t('settingsLibraries.emptyVlSuffix') }}
        </p>
      </CardContent>
    </Card>

    <!-- Standardized Add / Edit Virtual Library Modal -->
    <div
      v-if="vlModalMode"
      role="dialog"
      aria-modal="true"
      :aria-label="vlModalMode === 'create' ? t('settingsLibraries.addVirtualLibrary') : t('settingsLibraries.editVirtualLibrary')"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
    >
      <Card class="flex max-h-[90dvh] w-full max-w-2xl flex-col overflow-hidden shadow-2xl">
        <CardHeader class="flex-row items-start justify-between gap-3 shrink-0 border-b p-4 sm:p-6">
          <div class="min-w-0">
            <CardTitle class="text-base">
              {{ vlModalMode === 'create' ? t('settingsLibraries.addVirtualLibrary') : t('settingsLibraries.editVirtualLibrary') }}
            </CardTitle>
            <CardDescription>
              {{ t('settingsLibraries.vlModalDesc') }}
            </CardDescription>
          </div>
          <Button size="icon" variant="ghost" :aria-label="t('settingsLibraries.closeModalAria')" class="size-10 sm:size-8 shrink-0" @click="closeVlModal">
            <X class="size-4" />
          </Button>
        </CardHeader>

        <CardContent class="flex-1 min-h-0 space-y-4 overflow-y-auto p-4 sm:p-6">
          <!-- ALWAYS VISIBLE: Core Name, Type & Enabled -->
          <div class="grid gap-3 sm:grid-cols-2">
            <div class="space-y-1">
              <Label class="text-xs">{{ t('settingsLibraries.nameLabel') }}</Label>
              <Input
                v-model="vlName"
                :placeholder="t('settingsLibraries.vlNamePlaceholder')"
                class="h-10 text-base sm:h-9 sm:text-sm"
              />
            </div>
            <div class="space-y-1">
              <Label class="text-xs">{{ t('settingsLibraries.mediaTypeLabel') }}</Label>
              <select
                v-model="vlMediaType"
                class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-9 sm:text-sm"
              >
                <option value="any">{{ t('settingsLibraries.anyOption') }}</option>
                <option value="movies">{{ t('common.movies') }}</option>
                <option value="tv">{{ t('common.tvShows') }}</option>
                <option value="anime">{{ t('common.anime') }}</option>
              </select>
            </div>
          </div>

          <label class="flex min-h-10 cursor-pointer items-center gap-2 rounded-md border px-3 py-2 text-sm sm:min-h-8 sm:text-xs">
            <input v-model="vlEnabled" type="checkbox" class="accent-primary" />
            <span>{{ t('settingsLibraries.vlEnabledLabel') }}</span>
          </label>

          <!-- COLLAPSIBLE: Source Libraries -->
          <div v-if="libraries.length > 0" class="overflow-hidden rounded-lg border">
            <button
              type="button"
              class="flex w-full items-center justify-between gap-2 bg-muted/25 px-3.5 py-2.5 text-left hover:bg-muted/45 cursor-pointer"
              @click="vlOpenSources = !vlOpenSources"
            >
              <div class="min-w-0">
                <div class="text-xs font-medium">{{ t('settingsLibraries.sourceLibrariesTitle') }}</div>
                <div class="truncate text-[11px] text-muted-foreground">{{ vlSourcesSummary }}</div>
              </div>
              <ChevronDown v-if="vlOpenSources" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>
            <div v-if="vlOpenSources" class="space-y-2 border-t p-3.5">
              <p class="text-[11px] text-muted-foreground">
                {{ t('settingsLibraries.sourceLibrariesHint') }}
              </p>
              <div class="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
                <label
                  v-for="lib in libraries"
                  :key="lib.id"
                  class="flex min-h-10 cursor-pointer items-center justify-between gap-2 rounded-md border px-2.5 py-1.5 text-sm sm:min-h-8 sm:text-xs"
                >
                  <span class="flex min-w-0 items-center gap-2">
                    <input
                      type="checkbox"
                      class="accent-primary shrink-0"
                      :checked="vlLibraryIds.includes(lib.id)"
                      @change="toggleVlLibraryId(lib.id)"
                    />
                    <span class="truncate">{{ lib.name }}</span>
                  </span>
                  <Badge variant="secondary" class="shrink-0 text-[10px] uppercase">{{ lib.media_type }}</Badge>
                </label>
              </div>
            </div>
          </div>

          <!-- COLLAPSIBLE: Quality & Status Filters -->
          <div class="overflow-hidden rounded-lg border">
            <button
              type="button"
              class="flex w-full items-center justify-between gap-2 bg-muted/25 px-3.5 py-2.5 text-left hover:bg-muted/45 cursor-pointer"
              @click="vlOpenQuality = !vlOpenQuality"
            >
              <div class="min-w-0">
                <div class="text-xs font-medium">{{ t('settingsLibraries.qualityStatusTitle') }}</div>
                <div class="truncate text-[11px] text-muted-foreground">{{ vlQualitySummary }}</div>
              </div>
              <ChevronDown v-if="vlOpenQuality" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>
            <div v-if="vlOpenQuality" class="grid gap-3 border-t p-3.5 sm:grid-cols-2">
              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">{{ t('settingsLibraries.resolutionLabel') }}</Label>
                <select
                  v-model="vlResolution"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-sm"
                >
                  <option value="">{{ t('settingsLibraries.anyResolution') }}</option>
                  <option value="2160p">{{ t('settingsLibraries.res4k') }}</option>
                  <option value="1080p">1080p</option>
                  <option value="720p">720p</option>
                  <option value="480p">{{ t('settingsLibraries.resSd') }}</option>
                </select>
              </div>

              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">{{ t('settingsLibraries.hdrFormatLabel') }}</Label>
                <select
                  v-model="vlHdr"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-sm"
                >
                  <option value="">{{ t('settingsLibraries.anyOption') }}</option>
                  <option value="any_hdr">{{ t('settingsLibraries.anyHdr') }}</option>
                  <option value="DV">{{ t('settingsLibraries.hdrDv') }}</option>
                  <option value="HDR10+">HDR10+</option>
                  <option value="HDR10">HDR10</option>
                  <option value="HLG">HLG</option>
                </select>
              </div>

              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">{{ t('settingsLibraries.qualityProfileLabel') }}</Label>
                <select
                  v-model="vlProfileId"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-sm"
                >
                  <option value="">{{ t('settingsLibraries.anyProfile') }}</option>
                  <option v-for="p in compatibleVlProfiles" :key="p.id" :value="p.id">
                    {{ p.name }}
                  </option>
                </select>
              </div>

              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">{{ t('settingsLibraries.statusLabel') }}</Label>
                <select
                  v-model="vlStatus"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-sm"
                >
                  <option value="">{{ t('settingsLibraries.anyStatus') }}</option>
                  <option value="on_disk">{{ t('settingsLibraries.statusOnDisk') }}</option>
                  <option value="missing">{{ t('settingsLibraries.statusMissing') }}</option>
                  <option value="upgrade_wanted">{{ t('settingsLibraries.statusUpgradeWanted') }}</option>
                  <option value="monitored">{{ t('settingsLibraries.statusMonitored') }}</option>
                  <option value="unmonitored">{{ t('settingsLibraries.statusUnmonitored') }}</option>
                </select>
              </div>
            </div>
          </div>

          <!-- COLLAPSIBLE: Metadata, Language & Tags -->
          <div class="overflow-hidden rounded-lg border">
            <button
              type="button"
              class="flex w-full items-center justify-between gap-2 bg-muted/25 px-3.5 py-2.5 text-left hover:bg-muted/45 cursor-pointer"
              @click="vlOpenMeta = !vlOpenMeta"
            >
              <div class="min-w-0">
                <div class="text-xs font-medium">{{ t('settingsLibraries.metaLangTagsTitle') }}</div>
                <div class="truncate text-[11px] text-muted-foreground">{{ vlMetaSummary }}</div>
              </div>
              <ChevronDown v-if="vlOpenMeta" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>
            <div v-if="vlOpenMeta" class="grid gap-3 border-t p-3.5 sm:grid-cols-2">
              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">{{ t('settingsLibraries.languageLabel') }}</Label>
                <select
                  v-model="vlLanguage"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-sm"
                >
                  <option v-for="l in languageOptions" :key="l.value" :value="l.value">
                    {{ l.label }}
                  </option>
                </select>
              </div>

              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">{{ t('settingsLibraries.genreLabel') }}</Label>
                <Input v-model="vlGenre" class="h-10 text-base sm:h-8 sm:text-sm" :placeholder="t('settingsLibraries.genrePlaceholder')" />
              </div>

              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">{{ t('settingsLibraries.contentRatingLabel') }}</Label>
                <Input v-model="vlRating" class="h-10 text-base sm:h-8 sm:text-sm" :placeholder="t('settingsLibraries.contentRatingPlaceholder')" />
              </div>

              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">{{ t('settingsLibraries.tagsLabel') }}</Label>
                <Input v-model="vlTags" class="h-10 text-base sm:h-8 sm:text-sm" :placeholder="t('settingsLibraries.tagsPlaceholder')" />
              </div>
            </div>
          </div>

          <div
            v-if="vlError"
            role="alert"
            class="rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive wrap-anywhere"
          >
            {{ vlError }}
          </div>
        </CardContent>

        <div class="flex justify-end gap-2 border-t p-4 shrink-0 sm:px-6">
          <Button size="sm" variant="ghost" class="h-10 sm:h-9" @click="closeVlModal">{{ t('common.cancel') }}</Button>
          <Button size="sm" class="h-10 sm:h-9" :disabled="savingVl || !vlName.trim()" @click="submitVlModal">
            {{
              savingVl
                ? t('common.saving')
                : vlModalMode === 'create'
                  ? t('settingsLibraries.addVirtualLibrary')
                  : t('common.saveChanges')
            }}
          </Button>
        </div>
      </Card>
    </div>

    <!-- Standardized Add / Edit Physical Library Modal (shared with Setup Wizard) -->
    <LibraryFormModal
      :mode="modalMode"
      :library="editingLibrary"
      :profiles="profiles"
      :setting-default-rf-id="settingDefaultRfId"
      :external-error="modalError"
      @close="closeModal"
      @saved="onLibraryModalSaved"
      @folders-changed="load"
      @set-default-root-folder="setDefaultRootFolder"
      @request-delete-root-folder="onRequestDeleteRootFolder"
    />

    <!-- Shared Delete Confirmation Modal -->
    <div
      v-if="confirmTarget"
      role="dialog"
      aria-modal="true"
      :aria-label="t('settingsLibraries.confirmDeleteAria')"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
    >
      <Card class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden shadow-2xl">
        <CardHeader class="p-4 sm:p-6">
          <CardTitle class="text-base text-destructive wrap-anywhere">
            <template v-if="confirmTarget.kind === 'library'">
              {{ t('settingsLibraries.deleteLibraryTitle', { name: confirmTarget.item.name }) }}
            </template>
            <template v-else-if="confirmTarget.kind === 'virtual'">
              {{ t('settingsLibraries.deleteVlTitle', { name: confirmTarget.item.name }) }}
            </template>
            <template v-else>
              {{ t('settingsLibraries.removeRfTitle') }}
            </template>
          </CardTitle>
          <CardDescription class="wrap-anywhere">
            <template v-if="confirmTarget.kind === 'library'">
              {{
                t('settingsLibraries.deleteLibraryDesc', {
                  folders: confirmTarget.item.root_folders.length,
                  items: confirmTarget.item.item_count,
                  itemWord:
                    confirmTarget.item.item_count === 1
                      ? t('settingsLibraries.itemWordSingular')
                      : t('settingsLibraries.itemWordPlural'),
                })
              }}
            </template>
            <template v-else-if="confirmTarget.kind === 'virtual'">
              {{ t('settingsLibraries.deleteVlDesc') }}
            </template>
            <template v-else>
              {{ t('settingsLibraries.removeRfDescPrefix') }}
              <span class="break-all font-mono text-foreground">{{ confirmTarget.rf.path }}</span>
              {{ t('settingsLibraries.removeRfDescSuffix') }}
            </template>
          </CardDescription>
        </CardHeader>
        <div class="flex shrink-0 justify-end gap-2 border-t p-4 sm:px-6">
          <Button size="sm" variant="ghost" class="h-10 sm:h-9" :disabled="deletingConfirm" @click="closeConfirm">
            {{ t('common.cancel') }}
          </Button>
          <Button
            size="sm"
            variant="destructive"
            class="h-10 sm:h-9"
            :disabled="deletingConfirm"
            @click="executeConfirmDelete"
          >
            {{ deletingConfirm ? t('settingsLibraries.deleting') : t('common.delete') }}
          </Button>
        </div>
      </Card>
    </div>
  </div>
</template>

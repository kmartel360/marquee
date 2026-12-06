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
import { RouterLink } from 'vue-router'
import FolderBrowser from '@/components/FolderBrowser.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'
import {
  MINIMUM_AVAILABILITY_OPTIONS,
  MONITOR_PRESET_OPTIONS,
  type QualityProfileOption,
} from '@/lib/search'
import { useShellStore } from '@/stores/shell'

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
  files_seen?: number
  files_total?: number | null
}

type ConfirmDeleteTarget =
  | { kind: 'library'; item: LibraryItem }
  | { kind: 'virtual'; item: VirtualLibraryItem }
  | { kind: 'root_folder'; libraryId: string; rf: RootFolderItem }

const MEDIA_TYPES = [
  { value: 'movies', label: 'Movies' },
  { value: 'tv', label: 'TV Shows' },
  { value: 'anime', label: 'Anime' },
] as const

const LANGUAGE_OPTIONS = [
  { value: '', label: 'Any Language' },
  { value: 'en', label: 'English (en)' },
  { value: 'es', label: 'Spanish (es)' },
  { value: 'ja', label: 'Japanese (ja)' },
  { value: 'ko', label: 'Korean (ko)' },
  { value: 'fr', label: 'French (fr)' },
  { value: 'de', label: 'German (de)' },
  { value: 'it', label: 'Italian (it)' },
  { value: 'pt', label: 'Portuguese (pt)' },
  { value: 'zh', label: 'Chinese (zh)' },
  { value: 'hi', label: 'Hindi (hi)' },
  { value: 'ru', label: 'Russian (ru)' },
] as const

const libraries = ref<LibraryItem[]>([])
const virtualLibraries = ref<VirtualLibraryItem[]>([])
const profiles = ref<QualityProfileOption[]>([])
const tmdbConfigured = ref(true)
const activeScanJobs = ref<ScanJobStatus[]>([])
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

// Unified Add / Edit Library modal state
const modalMode = ref<'create' | 'edit' | null>(null)
const editingLibId = ref<string | null>(null)
const formType = ref('movies')
const formName = ref('Movies')
const formProfileId = ref('')
const formMonitorOnScan = ref(false)
const formMonitorPreset = ref('all')
const formMinAvailability = ref('released')
const formUseSeasonFolders = ref(true)
const formDefaultTags = ref('')
const formEnabled = ref(true)
const formFolderInput = ref('')
const stagedFolders = ref<string[]>([])
const showFolderBrowser = ref(false)
const libOpenScan = ref(false)
const libOpenTags = ref(false)
const savingModal = ref(false)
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

const activeMediaType = computed(() =>
  modalMode.value === 'edit' && editingLibrary.value
    ? editingLibrary.value.media_type
    : formType.value,
)

const compatibleProfiles = computed(() =>
  profiles.value.filter(
    (p) => p.media_type === 'any' || p.media_type === activeMediaType.value,
  ),
)

const parsedFormTags = computed(() => {
  const seen = new Set<string>()
  const out: string[] = []
  for (const raw of formDefaultTags.value.split(',')) {
    const t = raw.trim().toLowerCase()
    if (t && !seen.has(t)) {
      seen.add(t)
      out.push(t)
    }
  }
  return out
})

const libScanSummary = computed(() => {
  const monScan = formMonitorOnScan.value ? 'Monitor on scan' : 'Unmonitored on scan'
  if (activeMediaType.value === 'movies') {
    const avail =
      MINIMUM_AVAILABILITY_OPTIONS.find((o) => o.value === formMinAvailability.value)?.label ??
      formMinAvailability.value
    return `${avail} · ${monScan}`
  }
  const preset =
    MONITOR_PRESET_OPTIONS.find((o) => o.value === formMonitorPreset.value)?.label ??
    formMonitorPreset.value
  const sf = formUseSeasonFolders.value ? 'Season folders' : 'Flat folders'
  return `${preset} · ${sf} · ${monScan}`
})

const libTagsSummary = computed(() =>
  parsedFormTags.value.length > 0
    ? parsedFormTags.value.map((t) => `#${t}`).join('  ')
    : 'No default tags configured',
)

const vlSourcesSummary = computed(() =>
  vlLibraryIds.value.length === 0
    ? 'All physical libraries'
    : `${vlLibraryIds.value.length} library selected`,
)

const vlQualitySummary = computed(() => {
  const parts: string[] = []
  if (vlResolution.value) parts.push(vlResolution.value)
  if (vlHdr.value) parts.push(vlHdr.value === 'any_hdr' ? 'Any HDR' : vlHdr.value)
  if (vlProfileId.value) {
    const name = profiles.value.find((p) => p.id === vlProfileId.value)?.name
    if (name) parts.push(name)
  }
  if (vlStatus.value) parts.push(vlStatus.value.replace('_', ' '))
  return parts.length > 0 ? parts.join(' · ') : 'No quality or status filters'
})

const vlMetaSummary = computed(() => {
  const parts: string[] = []
  if (vlLanguage.value) {
    const label = LANGUAGE_OPTIONS.find((l) => l.value === vlLanguage.value)?.label ?? vlLanguage.value
    parts.push(label)
  }
  if (vlGenre.value.trim()) parts.push(vlGenre.value.trim())
  if (vlRating.value.trim()) parts.push(vlRating.value.trim())
  for (const t of vlTags.value
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)) {
    parts.push(`#${t}`)
  }
  return parts.length > 0 ? parts.join(' · ') : 'No metadata or tag filters'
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
    return { label: 'Missing', variant: 'destructive', badgeClass: '', barClass: 'bg-destructive' }
  }
  if (!health.writable) {
    return {
      label: 'Read-Only',
      variant: 'outline',
      badgeClass: 'border-amber-500/40 bg-amber-500/10 text-amber-300',
      barClass: 'bg-amber-400',
    }
  }
  const pct = folderUsedPercent(health)
  if (pct != null && pct >= 90) {
    return {
      label: 'Low Space',
      variant: 'outline',
      badgeClass: 'border-amber-500/40 bg-amber-500/10 text-amber-300',
      barClass: 'bg-amber-400',
    }
  }
  return { label: 'OK', variant: 'success', badgeClass: '', barClass: 'bg-emerald-400' }
}

async function pollScanStatus() {
  try {
    const jobs = await apiFetch<ScanJobStatus[]>('/api/v1/libraries/scan/status')
    const hadRunning = runningScans.value.length > 0
    activeScanJobs.value = jobs
    const stillRunning = jobs.some((j) => j.status === 'running' || j.status === 'queued')
    if (hadRunning && !stillRunning) {
      stopScanPolling()
      await load()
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
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load libraries'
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
    pills.push(vl.rules.hdr_format === 'any_hdr' ? 'Any HDR' : vl.rules.hdr_format)
  }
  if (vl.rules.quality_profile_id) {
    const pName = profiles.value.find((p) => p.id === vl.rules.quality_profile_id)?.name
    if (pName) pills.push(pName)
  }
  if (vl.rules.language) {
    const lang = LANGUAGE_OPTIONS.find((l) => l.value === vl.rules.language)?.label ?? vl.rules.language
    pills.push(lang)
  }
  if (vl.rules.genre) pills.push(vl.rules.genre)
  if (vl.rules.content_rating) pills.push(vl.rules.content_rating)
  if (vl.rules.status) pills.push(vl.rules.status.replace('_', ' '))
  for (const libId of vl.rules.library_ids ?? []) {
    const libName = libraries.value.find((l) => l.id === libId)?.name
    pills.push(libName ? `Library: ${libName}` : `Library: ${libId}`)
  }
  for (const t of vl.rules.tags ?? []) pills.push(`#${t}`)
  return pills
}

async function submitVlModal() {
  const name = vlName.value.trim()
  if (!name) {
    vlError.value = 'Virtual library name is required.'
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
      notice.value = `Virtual library '${name}' created`
    } else if (vlModalMode.value === 'edit' && editingVlId.value) {
      await apiFetch(`/api/v1/libraries/virtual/${editingVlId.value}`, {
        method: 'PATCH',
        body: JSON.stringify(payload),
      })
      notice.value = `Updated virtual library '${name}'`
    }
    closeVlModal()
    await load()
  } catch (err) {
    vlError.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save virtual library'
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
    notice.value = `${nextEnabled ? 'Enabled' : 'Disabled'} virtual library '${vl.name}'`
    await load()
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to update virtual library'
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
    notice.value = `${nextEnabled ? 'Enabled' : 'Disabled'} library '${lib.name}'`
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to update library'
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
    notice.value = 'Updated default root folder.'
    await load()
  } catch (err) {
    const msg = err instanceof ApiError ? err.displayMessage() : 'Failed to update default folder'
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
      notice.value = `Deleted library '${target.item.name}'`
    } else if (target.kind === 'virtual') {
      await apiFetch(`/api/v1/libraries/virtual/${target.item.id}`, { method: 'DELETE' })
      notice.value = `Deleted virtual library '${target.item.name}'`
    } else if (target.kind === 'root_folder') {
      await apiFetch(`/api/v1/libraries/${target.libraryId}/root-folders/${target.rf.id}`, {
        method: 'DELETE',
      })
      notice.value = `Removed root folder '${target.rf.path}'`
    }
    confirmTarget.value = null
    await load()
  } catch (err) {
    const msg = err instanceof ApiError ? err.displayMessage() : 'Delete failed'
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
  formType.value = 'movies'
  formName.value = ''
  formProfileId.value = ''
  formMonitorOnScan.value = false
  formMonitorPreset.value = 'all'
  formMinAvailability.value = 'released'
  formUseSeasonFolders.value = true
  formDefaultTags.value = ''
  formEnabled.value = true
  formFolderInput.value = ''
  stagedFolders.value = []
  showFolderBrowser.value = false
  libOpenScan.value = false
  libOpenTags.value = false
  modalError.value = null
}

function openEditModal(lib: LibraryItem) {
  modalMode.value = 'edit'
  editingLibId.value = lib.id
  formType.value = lib.media_type
  formName.value = lib.name
  formProfileId.value = lib.default_quality_profile_id ?? ''
  formMonitorOnScan.value = lib.monitor_on_scan
  formMonitorPreset.value = lib.default_monitor_preset || 'all'
  formMinAvailability.value = lib.default_minimum_availability || 'released'
  formUseSeasonFolders.value = lib.default_use_season_folders
  formDefaultTags.value = (lib.default_tags ?? []).join(', ')
  formEnabled.value = lib.enabled
  formFolderInput.value = ''
  stagedFolders.value = []
  showFolderBrowser.value = false
  libOpenScan.value = false
  libOpenTags.value = (lib.default_tags ?? []).length > 0
  modalError.value = null
}

function closeModal() {
  modalMode.value = null
  editingLibId.value = null
  modalError.value = null
  showFolderBrowser.value = false
}

async function handleAddFolder(pathOverride?: string) {
  const path = (pathOverride ?? formFolderInput.value).trim()
  if (!path) return
  modalError.value = null

  if (modalMode.value === 'create') {
    if (!stagedFolders.value.includes(path)) {
      stagedFolders.value = [...stagedFolders.value, path]
    }
    formFolderInput.value = ''
    showFolderBrowser.value = false
    return
  }

  if (modalMode.value === 'edit' && editingLibrary.value) {
    try {
      await apiFetch(`/api/v1/libraries/${editingLibrary.value.id}/root-folders`, {
        method: 'POST',
        body: JSON.stringify({
          path,
          is_default: editingLibrary.value.root_folders.length === 0,
        }),
      })
      formFolderInput.value = ''
      showFolderBrowser.value = false
      await load()
    } catch (err) {
      modalError.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add folder'
    }
  }
}

function removeStagedFolder(path: string) {
  stagedFolders.value = stagedFolders.value.filter((p) => p !== path)
}

function makeStagedDefault(path: string) {
  stagedFolders.value = [path, ...stagedFolders.value.filter((p) => p !== path)]
}

async function submitModal() {
  const name = formName.value.trim()
  if (!name) {
    modalError.value = 'Library name is required.'
    return
  }

  savingModal.value = true
  modalError.value = null
  notice.value = null

  try {
    if (modalMode.value === 'create') {
      const pending = formFolderInput.value.trim()
      const rootPaths =
        pending && !stagedFolders.value.includes(pending)
          ? [...stagedFolders.value, pending]
          : [...stagedFolders.value]

      await apiFetch('/api/v1/libraries', {
        method: 'POST',
        body: JSON.stringify({
          name,
          media_type: formType.value,
          default_quality_profile_id: formProfileId.value || undefined,
          default_monitor_preset: formMonitorPreset.value,
          default_minimum_availability: formMinAvailability.value,
          default_use_season_folders: formUseSeasonFolders.value,
          monitor_on_scan: formMonitorOnScan.value,
          default_tags: [...parsedFormTags.value],
          root_paths: rootPaths,
        }),
      })
      notice.value = `Library '${name}' created with ${rootPaths.length} folder(s)`
    } else if (modalMode.value === 'edit' && editingLibrary.value) {
      const pendingPath = formFolderInput.value.trim()
      if (pendingPath) {
        await apiFetch(`/api/v1/libraries/${editingLibrary.value.id}/root-folders`, {
          method: 'POST',
          body: JSON.stringify({
            path: pendingPath,
            is_default: editingLibrary.value.root_folders.length === 0,
          }),
        })
      }

      await apiFetch(`/api/v1/libraries/${editingLibrary.value.id}`, {
        method: 'PATCH',
        body: JSON.stringify({
          name,
          default_quality_profile_id: formProfileId.value,
          monitor_on_scan: formMonitorOnScan.value,
          default_monitor_preset: formMonitorPreset.value,
          default_minimum_availability: formMinAvailability.value,
          default_use_season_folders: formUseSeasonFolders.value,
          default_tags: [...parsedFormTags.value],
          enabled: formEnabled.value,
        }),
      })
      notice.value = `Updated library '${name}'`
    }

    closeModal()
    await load()
  } catch (err) {
    modalError.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save library'
  } finally {
    savingModal.value = false
  }
}

async function scanLibrary(lib: LibraryItem) {
  error.value = null
  notice.value = null
  scanningId.value = lib.id
  try {
    await apiFetch<{ job_id: string; status: string }>(
      `/api/v1/libraries/${lib.id}/scan?background=true`,
      { method: 'POST' },
    )
    notice.value = `Background scan started for '${lib.name}'.`
    startScanPolling()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Scan failed'
  } finally {
    scanningId.value = null
  }
}

async function scanAllLibraries() {
  error.value = null
  notice.value = null
  scanningAll.value = true
  try {
    await apiFetch('/api/v1/libraries/scan-all?background=true', { method: 'POST' })
    notice.value = 'Background scan started for all enabled libraries.'
    startScanPolling()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Scan all failed'
  } finally {
    scanningAll.value = false
  }
}
</script>

<template>
  <div class="space-y-6">
    <div
      v-if="notice"
      class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-300"
    >
      <CircleCheck class="size-4 shrink-0" />
      <span>{{ notice }}</span>
    </div>
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
    >
      {{ error }}
    </div>

    <!-- Active Scan Progress Banner -->
    <div
      v-if="runningScans.length > 0"
      class="space-y-2 rounded-md border border-sky-500/40 bg-sky-500/10 px-4 py-3 text-xs text-sky-200"
    >
      <div
        v-for="job in runningScans"
        :key="job.job_id"
        class="flex flex-wrap items-center justify-between gap-2"
      >
        <div class="flex items-center gap-2 font-medium">
          <span class="inline-block size-2 rounded-full bg-sky-400 animate-pulse" />
          <span>Scanning {{ job.library_name }}…</span>
        </div>
        <span class="font-mono text-sky-300">
          {{
            job.files_total
              ? `${job.files_seen ?? 0} / ${job.files_total} files`
              : `${job.files_seen ?? 0} files indexed`
          }}
        </span>
      </div>
    </div>

    <!-- TMDB Callout (when not yet configured) -->
    <div
      v-if="!tmdbConfigured"
      class="flex flex-wrap items-center justify-between gap-3 rounded-md border border-amber-500/40 bg-amber-500/10 px-4 py-3 text-sm"
    >
      <div class="flex min-w-0 items-center gap-2.5">
        <Database class="size-4 shrink-0 text-amber-300" />
        <p class="text-xs text-amber-200">
          <span class="font-medium">TMDB API key not configured.</span>
          Add a TMDB key under <span class="font-medium">Integrations → Metadata Providers</span> to fetch posters, overviews, and unify multi-version titles.
        </p>
      </div>
      <Button as-child size="sm" variant="outline" class="shrink-0">
        <RouterLink to="/settings/metadata">
          Configure Metadata
          <ArrowRight class="size-3.5" />
        </RouterLink>
      </Button>
    </div>

    <!-- Configured Libraries -->
    <Card>
      <CardHeader class="flex-row flex-wrap items-start justify-between gap-3 space-y-0">
        <div>
          <CardTitle class="flex items-center gap-2">
            <Library class="size-4" />
            Libraries ({{ libraries.length }})
          </CardTitle>
          <CardDescription>
            Connect one or more root folders per library, monitor disk capacity, manage defaults, or run a disk scan.
          </CardDescription>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <Button
            v-if="libraries.length > 0"
            size="sm"
            variant="outline"
            :disabled="scanningAll"
            @click="scanAllLibraries"
          >
            <Play class="size-3.5" />
            {{ scanningAll ? 'Starting…' : 'Scan All' }}
          </Button>
          <Button size="sm" @click="openCreateModal">
            <Plus class="size-3.5" />
            Add Library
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
            <div class="flex flex-wrap items-start justify-between gap-3">
              <div class="min-w-0 flex-1 space-y-1.5">
                <div class="flex flex-wrap items-center gap-1.5 text-sm font-medium">
                  <span class="truncate">{{ lib.name }}</span>
                  <Badge variant="secondary" class="text-[10px] uppercase">{{ lib.media_type }}</Badge>
                  <Badge
                    v-if="!lib.enabled"
                    variant="outline"
                    class="text-[10px] uppercase text-muted-foreground"
                  >
                    Disabled
                  </Badge>
                  <Badge variant="outline" class="text-[10px] text-muted-foreground">
                    {{ lib.item_count }} {{ lib.item_count === 1 ? 'item' : 'items' }}
                    <template v-if="lib.total_size_bytes > 0">
                      · {{ formatBytes(lib.total_size_bytes) }}
                    </template>
                  </Badge>
                  <Badge variant="outline" class="text-[10px]">
                    {{
                      lib.default_quality_profile_name
                        ? `Default: ${lib.default_quality_profile_name}`
                        : 'Profile: Match on scan'
                    }}
                  </Badge>
                  <Badge
                    :variant="lib.monitor_on_scan ? 'success' : 'outline'"
                    class="text-[10px]"
                  >
                    {{ lib.monitor_on_scan ? 'Monitor on scan' : 'Unmonitored on scan' }}
                  </Badge>
                  <Badge
                    v-for="tag in lib.default_tags ?? []"
                    :key="tag"
                    variant="secondary"
                    class="text-[10px]"
                  >
                    #{{ tag }}
                  </Badge>
                </div>
              </div>

              <div class="flex flex-wrap items-center gap-2 shrink-0">
                <Button
                  size="sm"
                  variant="outline"
                  :disabled="scanningId === lib.id || lib.root_folders.length === 0"
                  @click="scanLibrary(lib)"
                >
                  <Play class="size-3.5" />
                  {{ scanningId === lib.id ? 'Scanning…' : 'Scan' }}
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  :disabled="togglingLibId === lib.id"
                  @click="toggleLibraryEnabled(lib)"
                >
                  {{ lib.enabled ? 'Disable' : 'Enable' }}
                </Button>
                <Button size="sm" variant="outline" @click="openEditModal(lib)">
                  <Pencil class="size-3.5" />
                  Edit
                </Button>
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label="Delete library"
                  title="Delete library"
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
                class="space-y-1.5 rounded-md border bg-muted/20 px-3 py-2"
              >
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="flex min-w-0 items-center gap-2 font-mono text-xs text-muted-foreground">
                    <Folder class="size-3.5 shrink-0 opacity-70" />
                    <span class="min-w-0 break-all text-foreground">{{ rf.path }}</span>
                    <Badge
                      v-if="rf.is_default"
                      variant="outline"
                      class="shrink-0 border-sky-500/40 bg-sky-500/10 font-sans text-[10px] text-sky-300"
                    >
                      Default
                    </Badge>
                    <Badge
                      :variant="folderStatus(rf.health).variant"
                      :class="['shrink-0 font-sans text-[10px]', folderStatus(rf.health).badgeClass]"
                    >
                      {{ folderStatus(rf.health).label }}
                    </Badge>
                  </div>

                  <div class="flex items-center gap-2 shrink-0">
                    <span
                      v-if="rf.health.free_bytes != null && rf.health.total_bytes != null"
                      class="font-mono text-[11px] text-muted-foreground"
                    >
                      {{ formatBytes(rf.health.free_bytes) }} free / {{ formatBytes(rf.health.total_bytes) }}
                    </span>
                    <Button
                      v-if="!rf.is_default && lib.root_folders.length > 1"
                      size="sm"
                      variant="outline"
                      class="h-6 px-2 text-[10px]"
                      :disabled="settingDefaultRfId === rf.id"
                      @click="setDefaultRootFolder(lib.id, rf.id)"
                    >
                      Set Default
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
              <p v-if="lib.root_folders.length === 0" class="text-xs text-amber-400">
                No folders attached yet. Click Edit to add one.
              </p>
            </div>
          </div>
        </div>

        <div
          v-else
          class="flex flex-col items-center justify-center rounded-lg border border-dashed p-8 text-center"
        >
          <Library class="size-8 text-muted-foreground/50" />
          <p class="mt-2 text-sm font-medium">No libraries configured yet</p>
          <p class="mt-1 max-w-sm text-xs text-muted-foreground">
            Add your Movies, TV Shows, or Anime folders to start indexing and managing media.
          </p>
          <Button size="sm" class="mt-4" @click="openCreateModal">
            <Plus class="size-3.5" />
            Add Your First Library
          </Button>
        </div>
      </CardContent>
    </Card>

    <!-- Virtual Libraries -->
    <Card>
      <CardHeader class="flex-row flex-wrap items-start justify-between gap-3 space-y-0">
        <div>
          <CardTitle class="flex items-center gap-2">
            <Layers class="size-4" />
            Virtual Libraries ({{ virtualLibraries.length }})
          </CardTitle>
          <CardDescription>
            Create dynamic sidebar views filtered by source library, resolution, HDR, language, genre, tags, or status — without duplicating files on disk.
          </CardDescription>
        </div>
        <Button size="sm" variant="outline" @click="openCreateVlModal">
          <Plus class="size-3.5" />
          Add Virtual Library
        </Button>
      </CardHeader>

      <CardContent>
        <div v-if="virtualLibraries.length > 0" class="divide-y rounded-md border">
          <div
            v-for="vl in virtualLibraries"
            :key="vl.id"
            class="flex flex-wrap items-center justify-between gap-3 p-3.5"
            :class="{ 'opacity-65': !vl.enabled }"
          >
            <div class="min-w-0 flex-1 space-y-1">
              <div class="flex flex-wrap items-center gap-2 text-sm font-medium">
                <span class="truncate">{{ vl.name }}</span>
                <Badge variant="secondary" class="text-[10px] uppercase">{{ vl.media_type }}</Badge>
                <Badge
                  v-if="!vl.enabled"
                  variant="outline"
                  class="text-[10px] uppercase text-muted-foreground"
                >
                  Disabled
                </Badge>
              </div>
              <div class="flex flex-wrap gap-1.5">
                <Badge
                  v-for="pill in summarizeVlRules(vl)"
                  :key="pill"
                  variant="outline"
                  class="text-[10px]"
                >
                  {{ pill }}
                </Badge>
                <span v-if="summarizeVlRules(vl).length === 0" class="text-xs text-muted-foreground">
                  Matches all {{ vl.media_type === 'any' ? 'media' : vl.media_type }}
                </span>
              </div>
            </div>

            <div class="flex flex-wrap items-center gap-2 shrink-0">
              <Button
                size="sm"
                variant="outline"
                :disabled="togglingVlId === vl.id"
                @click="toggleVirtualLibraryEnabled(vl)"
              >
                {{ vl.enabled ? 'Disable' : 'Enable' }}
              </Button>
              <Button size="sm" variant="outline" @click="openEditVlModal(vl)">
                <Pencil class="size-3.5" />
                Edit
              </Button>
              <Button
                size="icon"
                variant="ghost"
                aria-label="Delete virtual library"
                title="Delete virtual library"
                @click="requestDelete({ kind: 'virtual', item: vl })"
              >
                <Trash2 class="size-4 text-destructive" />
              </Button>
            </div>
          </div>
        </div>

        <p v-else class="rounded-lg border border-dashed p-6 text-center text-xs text-muted-foreground">
          No virtual libraries yet. Create smart views like <span class="font-medium text-foreground">4K Movies</span> or <span class="font-medium text-foreground">Spanish TV Shows</span> to pin them in your sidebar.
        </p>
      </CardContent>
    </Card>

    <!-- Standardized Add / Edit Virtual Library Modal -->
    <div
      v-if="vlModalMode"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
      @click.self="closeVlModal"
    >
      <Card class="flex max-h-[90dvh] w-full max-w-2xl flex-col shadow-2xl">
        <CardHeader class="flex-row items-start justify-between gap-3 shrink-0 border-b p-4 sm:p-6">
          <div class="min-w-0">
            <CardTitle class="text-base">
              {{ vlModalMode === 'create' ? 'Add Virtual Library' : 'Edit Virtual Library' }}
            </CardTitle>
            <CardDescription>
              Combine any filter rules below. Matching titles appear dynamically in this sidebar view.
            </CardDescription>
          </div>
          <Button size="icon" variant="ghost" aria-label="Close modal" class="shrink-0" @click="closeVlModal">
            <X class="size-4" />
          </Button>
        </CardHeader>

        <CardContent class="flex-1 min-h-0 space-y-4 overflow-y-auto p-4 sm:p-6">
          <!-- ALWAYS VISIBLE: Core Name, Type & Enabled -->
          <div class="grid gap-3 sm:grid-cols-2">
            <div class="space-y-1">
              <Label class="text-xs">Name</Label>
              <Input
                v-model="vlName"
                placeholder="e.g. 4K Movies or Spanish TV Shows"
                class="h-10 text-base sm:h-9 sm:text-sm"
              />
            </div>
            <div class="space-y-1">
              <Label class="text-xs">Media Type</Label>
              <select
                v-model="vlMediaType"
                class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-9 sm:text-sm"
              >
                <option value="any">Any</option>
                <option value="movies">Movies</option>
                <option value="tv">TV Shows</option>
                <option value="anime">Anime</option>
              </select>
            </div>
          </div>

          <label class="flex min-h-10 cursor-pointer items-center gap-2 rounded-md border px-3 py-2 text-sm sm:min-h-8 sm:text-xs">
            <input v-model="vlEnabled" type="checkbox" class="accent-primary" />
            <span>Enabled (show in sidebar and allow viewing)</span>
          </label>

          <!-- COLLAPSIBLE: Source Libraries -->
          <div v-if="libraries.length > 0" class="overflow-hidden rounded-lg border">
            <button
              type="button"
              class="flex w-full items-center justify-between gap-2 bg-muted/25 px-3.5 py-2.5 text-left hover:bg-muted/45 cursor-pointer"
              @click="vlOpenSources = !vlOpenSources"
            >
              <div class="min-w-0">
                <div class="text-xs font-medium">Source Libraries</div>
                <div class="truncate text-[11px] text-muted-foreground">{{ vlSourcesSummary }}</div>
              </div>
              <ChevronDown v-if="vlOpenSources" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>
            <div v-if="vlOpenSources" class="space-y-2 border-t p-3.5">
              <p class="text-[11px] text-muted-foreground">
                Restrict this view to specific physical libraries. Leave all unchecked to include every library.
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
                <div class="text-xs font-medium">Quality &amp; Status Filters</div>
                <div class="truncate text-[11px] text-muted-foreground">{{ vlQualitySummary }}</div>
              </div>
              <ChevronDown v-if="vlOpenQuality" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>
            <div v-if="vlOpenQuality" class="grid gap-3 border-t p-3.5 sm:grid-cols-2">
              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">Resolution</Label>
                <select
                  v-model="vlResolution"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-sm"
                >
                  <option value="">Any Resolution</option>
                  <option value="2160p">4K (2160p)</option>
                  <option value="1080p">1080p</option>
                  <option value="720p">720p</option>
                  <option value="480p">SD (480p)</option>
                </select>
              </div>

              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">HDR Format</Label>
                <select
                  v-model="vlHdr"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-sm"
                >
                  <option value="">Any</option>
                  <option value="any_hdr">Any HDR</option>
                  <option value="DV">Dolby Vision (DV)</option>
                  <option value="HDR10+">HDR10+</option>
                  <option value="HDR10">HDR10</option>
                  <option value="HLG">HLG</option>
                </select>
              </div>

              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">Quality Profile</Label>
                <select
                  v-model="vlProfileId"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-sm"
                >
                  <option value="">Any Profile</option>
                  <option v-for="p in profiles" :key="p.id" :value="p.id">
                    {{ p.name }}
                  </option>
                </select>
              </div>

              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">Status</Label>
                <select
                  v-model="vlStatus"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-sm"
                >
                  <option value="">Any Status</option>
                  <option value="on_disk">On Disk</option>
                  <option value="missing">Missing</option>
                  <option value="upgrade_wanted">Upgrade Wanted</option>
                  <option value="monitored">Monitored</option>
                  <option value="unmonitored">Unmonitored</option>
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
                <div class="text-xs font-medium">Metadata, Language &amp; Tags</div>
                <div class="truncate text-[11px] text-muted-foreground">{{ vlMetaSummary }}</div>
              </div>
              <ChevronDown v-if="vlOpenMeta" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>
            <div v-if="vlOpenMeta" class="grid gap-3 border-t p-3.5 sm:grid-cols-2">
              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">Language (Original or Audio Track)</Label>
                <select
                  v-model="vlLanguage"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-sm"
                >
                  <option v-for="l in LANGUAGE_OPTIONS" :key="l.value" :value="l.value">
                    {{ l.label }}
                  </option>
                </select>
              </div>

              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">Genre (optional)</Label>
                <Input v-model="vlGenre" class="h-10 text-base sm:h-8 sm:text-sm" placeholder="e.g. Science Fiction, Drama" />
              </div>

              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">Content Rating (optional)</Label>
                <Input v-model="vlRating" class="h-10 text-base sm:h-8 sm:text-sm" placeholder="e.g. PG, PG-13, TV-MA" />
              </div>

              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">Tags (comma-separated)</Label>
                <Input v-model="vlTags" class="h-10 text-base sm:h-8 sm:text-sm" placeholder="e.g. spanish, family, hdr" />
              </div>
            </div>
          </div>

          <div
            v-if="vlError"
            class="rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive"
          >
            {{ vlError }}
          </div>
        </CardContent>

        <div class="flex justify-end gap-2 border-t p-4 shrink-0 sm:px-6">
          <Button size="sm" variant="ghost" @click="closeVlModal">Cancel</Button>
          <Button size="sm" :disabled="savingVl || !vlName.trim()" @click="submitVlModal">
            {{
              savingVl
                ? 'Saving…'
                : vlModalMode === 'create'
                  ? 'Add Virtual Library'
                  : 'Save Changes'
            }}
          </Button>
        </div>
      </Card>
    </div>

    <!-- Standardized Add / Edit Physical Library Modal -->
    <div
      v-if="modalMode"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
      @click.self="closeModal"
    >
      <Card class="flex max-h-[90dvh] w-full max-w-2xl flex-col shadow-2xl">
        <CardHeader class="flex-row items-start justify-between gap-3 shrink-0 border-b p-4 sm:p-6">
          <div class="min-w-0">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <span>{{ modalMode === 'create' ? 'Add Library' : 'Edit Library' }}</span>
              <Badge
                v-if="modalMode === 'edit' && editingLibrary"
                variant="secondary"
                class="text-[10px] uppercase"
              >
                {{ editingLibrary.media_type }}
              </Badge>
            </CardTitle>
            <CardDescription>
              {{
                modalMode === 'create'
                  ? 'Attach one or more root folders. Default Quality Profile is optional — leave unset to match existing files on scan.'
                  : 'Update library name, attached folders, scan defaults, and default tags.'
              }}
            </CardDescription>
          </div>
          <Button size="icon" variant="ghost" aria-label="Close modal" class="shrink-0" @click="closeModal">
            <X class="size-4" />
          </Button>
        </CardHeader>

        <CardContent class="flex-1 min-h-0 space-y-4 overflow-y-auto p-4 sm:p-6">
          <!-- Media Type Picker (Create only) -->
          <div v-if="modalMode === 'create'" class="space-y-1.5 rounded-lg border bg-muted/20 p-3">
            <Label class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              Media Type
            </Label>
            <div class="grid grid-cols-3 gap-2">
              <button
                v-for="mt in MEDIA_TYPES"
                :key="mt.value"
                type="button"
                class="rounded-md border px-3 py-2 text-xs font-medium transition-colors cursor-pointer"
                :class="
                  formType === mt.value
                    ? 'border-primary bg-primary/15 text-foreground'
                    : 'border-border bg-background text-muted-foreground hover:bg-secondary'
                "
                @click="formType = mt.value"
              >
                {{ mt.label }}
              </button>
            </div>
          </div>

          <!-- ALWAYS VISIBLE: Core Name & Default Profile -->
          <div class="grid gap-3 sm:grid-cols-2">
            <div class="space-y-1">
              <Label class="text-xs">Library Name</Label>
              <Input
                v-model="formName"
                placeholder="e.g. Movies or 4K Movies"
                class="h-10 text-base sm:h-9 sm:text-sm"
              />
            </div>

            <div class="space-y-1">
              <Label class="text-xs">Default Quality Profile (Optional)</Label>
              <select
                v-model="formProfileId"
                class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-9 sm:text-sm"
              >
                <option value="">None (Match existing files on scan)</option>
                <option v-for="p in compatibleProfiles" :key="p.id" :value="p.id">
                  {{ p.name }}
                </option>
              </select>
            </div>
          </div>

          <!-- ALWAYS VISIBLE: Root Folders -->
          <div class="space-y-2.5 rounded-lg border bg-muted/20 p-3.5">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <Label class="text-xs">
                Root Folders ({{
                  modalMode === 'create'
                    ? stagedFolders.length
                    : (editingLibrary?.root_folders.length ?? 0)
                }})
              </Label>
              <span class="text-[11px] text-muted-foreground">
                New imports go to the Default folder
              </span>
            </div>

            <!-- Create mode staged folders -->
            <div
              v-if="modalMode === 'create' && stagedFolders.length > 0"
              class="divide-y rounded-md border bg-background"
            >
              <div
                v-for="(path, idx) in stagedFolders"
                :key="path"
                class="flex flex-wrap items-center justify-between gap-2 px-3 py-2 font-mono text-xs"
              >
                <div class="flex min-w-0 items-center gap-2">
                  <Folder class="size-3.5 shrink-0 text-muted-foreground" />
                  <span class="min-w-0 break-all">{{ path }}</span>
                  <Badge
                    v-if="idx === 0"
                    variant="outline"
                    class="shrink-0 border-sky-500/40 bg-sky-500/10 font-sans text-[10px] text-sky-300"
                  >
                    Default
                  </Badge>
                </div>
                <div class="flex items-center gap-2 shrink-0 font-sans">
                  <Button
                    v-if="idx > 0"
                    size="sm"
                    variant="outline"
                    class="h-6 px-2 text-[10px]"
                    @click="makeStagedDefault(path)"
                  >
                    Set Default
                  </Button>
                  <button
                    type="button"
                    class="text-muted-foreground hover:text-destructive cursor-pointer"
                    aria-label="Remove folder"
                    title="Remove folder"
                    @click="removeStagedFolder(path)"
                  >
                    <X class="size-3.5" />
                  </button>
                </div>
              </div>
            </div>

            <!-- Edit mode existing folders -->
            <div
              v-if="modalMode === 'edit' && editingLibrary"
              class="divide-y rounded-md border bg-background"
            >
              <div
                v-for="rf in editingLibrary.root_folders"
                :key="rf.id"
                class="flex flex-wrap items-center justify-between gap-2 px-3 py-2 font-mono text-xs"
              >
                <div class="flex min-w-0 items-center gap-2">
                  <Folder class="size-3.5 shrink-0 text-muted-foreground" />
                  <span class="min-w-0 break-all">{{ rf.path }}</span>
                  <Badge
                    v-if="rf.is_default"
                    variant="outline"
                    class="shrink-0 border-sky-500/40 bg-sky-500/10 font-sans text-[10px] text-sky-300"
                  >
                    Default
                  </Badge>
                  <Badge
                    :variant="folderStatus(rf.health).variant"
                    :class="['shrink-0 font-sans text-[10px]', folderStatus(rf.health).badgeClass]"
                  >
                    {{ folderStatus(rf.health).label }}
                  </Badge>
                </div>
                <div class="flex items-center gap-2 shrink-0 font-sans">
                  <span
                    v-if="rf.health.free_bytes != null"
                    class="font-mono text-[11px] text-muted-foreground"
                  >
                    {{ formatBytes(rf.health.free_bytes) }} free
                  </span>
                  <Button
                    v-if="!rf.is_default && editingLibrary.root_folders.length > 1"
                    size="sm"
                    variant="outline"
                    class="h-6 px-2 text-[10px]"
                    :disabled="settingDefaultRfId === rf.id"
                    @click="setDefaultRootFolder(editingLibrary.id, rf.id)"
                  >
                    Set Default
                  </Button>
                  <button
                    type="button"
                    class="text-muted-foreground hover:text-destructive cursor-pointer"
                    aria-label="Remove folder"
                    title="Remove folder"
                    @click="requestDelete({ kind: 'root_folder', libraryId: editingLibrary.id, rf })"
                  >
                    <X class="size-3.5" />
                  </button>
                </div>
              </div>
              <p
                v-if="editingLibrary.root_folders.length === 0"
                class="p-3 text-center text-xs text-muted-foreground"
              >
                No folders attached yet.
              </p>
            </div>

            <div class="flex flex-wrap gap-2 pt-0.5">
              <Input
                v-model="formFolderInput"
                placeholder="/data/media/movies"
                class="h-9 sm:h-8 min-w-0 flex-1 font-mono text-base sm:text-xs"
                @keyup.enter="handleAddFolder()"
              />
              <Button size="sm" variant="outline" class="h-8 text-xs" @click="showFolderBrowser = !showFolderBrowser">
                Browse
              </Button>
              <Button
                size="sm"
                variant="secondary"
                class="h-8 text-xs"
                :disabled="!formFolderInput.trim()"
                @click="handleAddFolder()"
              >
                <Plus class="size-3" />
                Add Folder
              </Button>
            </div>

            <FolderBrowser
              v-if="showFolderBrowser"
              :initial-path="formFolderInput || '/'"
              @select="(p) => handleAddFolder(p)"
              @cancel="showFolderBrowser = false"
            />
          </div>

          <!-- COLLAPSIBLE 1: Scan & Lifecycle Defaults -->
          <div class="overflow-hidden rounded-lg border">
            <button
              type="button"
              class="flex w-full items-center justify-between gap-2 bg-muted/25 px-3.5 py-2.5 text-left hover:bg-muted/45 cursor-pointer"
              @click="libOpenScan = !libOpenScan"
            >
              <div class="min-w-0">
                <div class="text-xs font-medium">Scan &amp; Lifecycle Defaults</div>
                <div class="truncate text-[11px] text-muted-foreground">{{ libScanSummary }}</div>
              </div>
              <ChevronDown v-if="libOpenScan" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>

            <div v-if="libOpenScan" class="space-y-3 border-t p-3.5">
              <div v-if="activeMediaType === 'movies'" class="space-y-1">
                <Label class="text-xs text-muted-foreground">Default Min. Availability</Label>
                <select
                  v-model="formMinAvailability"
                  class="flex h-10 sm:h-8 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                >
                  <option v-for="opt in MINIMUM_AVAILABILITY_OPTIONS" :key="opt.value" :value="opt.value">
                    {{ opt.label }}
                  </option>
                </select>
              </div>
              <div v-else class="grid gap-3 sm:grid-cols-2">
                <div class="space-y-1">
                  <Label class="text-xs text-muted-foreground">Default Monitor Preset</Label>
                  <select
                    v-model="formMonitorPreset"
                    class="flex h-10 sm:h-8 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  >
                    <option v-for="opt in MONITOR_PRESET_OPTIONS" :key="opt.value" :value="opt.value">
                      {{ opt.label }}
                    </option>
                  </select>
                </div>
                <div class="flex items-end pb-1">
                  <label class="flex items-center gap-2 text-xs cursor-pointer">
                    <input v-model="formUseSeasonFolders" type="checkbox" class="accent-primary" />
                    Use Season Folders
                  </label>
                </div>
              </div>

              <div class="flex flex-wrap gap-4 pt-1">
                <label class="flex items-center gap-2 text-xs cursor-pointer">
                  <input v-model="formMonitorOnScan" type="checkbox" class="accent-primary" />
                  Monitor newly scanned items
                </label>
                <label v-if="modalMode === 'edit'" class="flex items-center gap-2 text-xs cursor-pointer">
                  <input v-model="formEnabled" type="checkbox" class="accent-primary" />
                  Library enabled
                </label>
              </div>
            </div>
          </div>

          <!-- COLLAPSIBLE 2: Default Tags & Routing -->
          <div class="overflow-hidden rounded-lg border">
            <button
              type="button"
              class="flex w-full items-center justify-between gap-2 bg-muted/25 px-3.5 py-2.5 text-left hover:bg-muted/45 cursor-pointer"
              @click="libOpenTags = !libOpenTags"
            >
              <div class="min-w-0">
                <div class="text-xs font-medium">Default Tags &amp; Routing</div>
                <div class="truncate text-[11px] text-muted-foreground">{{ libTagsSummary }}</div>
              </div>
              <ChevronDown v-if="libOpenTags" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>

            <div v-if="libOpenTags" class="space-y-2.5 border-t p-3.5">
              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">Default Tags (comma-separated)</Label>
                <Input
                  v-model="formDefaultTags"
                  placeholder="e.g. 4k, hdr, private-tracker"
                  class="h-10 text-base sm:h-8 sm:text-sm"
                />
                <p class="text-[11px] text-muted-foreground">
                  Automatically applied to titles added or scanned into this library — used for Download Client, Indexer, Delay Profile, and Virtual Library routing.
                </p>
              </div>
              <div v-if="parsedFormTags.length > 0" class="flex flex-wrap gap-1.5">
                <Badge v-for="t in parsedFormTags" :key="t" variant="secondary" class="text-[11px]">
                  #{{ t }}
                </Badge>
              </div>
            </div>
          </div>

          <div
            v-if="modalError"
            class="rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive"
          >
            {{ modalError }}
          </div>
        </CardContent>

        <div class="flex justify-end gap-2 border-t p-4 shrink-0 sm:px-6">
          <Button size="sm" variant="ghost" @click="closeModal">Cancel</Button>
          <Button size="sm" :disabled="savingModal || !formName.trim()" @click="submitModal">
            {{
              savingModal
                ? 'Saving…'
                : modalMode === 'create'
                  ? 'Add Library'
                  : 'Save Changes'
            }}
          </Button>
        </div>
      </Card>
    </div>

    <!-- Shared Delete Confirmation Modal -->
    <div
      v-if="confirmTarget"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
      @click.self="closeConfirm"
    >
      <Card class="w-full max-w-md shadow-2xl">
        <CardHeader class="p-4 sm:p-6">
          <CardTitle class="text-base text-destructive">
            <template v-if="confirmTarget.kind === 'library'">
              Delete '{{ confirmTarget.item.name }}'?
            </template>
            <template v-else-if="confirmTarget.kind === 'virtual'">
              Delete Virtual Library '{{ confirmTarget.item.name }}'?
            </template>
            <template v-else>
              Remove Root Folder?
            </template>
          </CardTitle>
          <CardDescription>
            <template v-if="confirmTarget.kind === 'library'">
              This removes the library and its {{ confirmTarget.item.root_folders.length }} root folder mapping(s) from Marquee ({{ confirmTarget.item.item_count }} tracked {{ confirmTarget.item.item_count === 1 ? 'item' : 'items' }}). Media files on disk are NOT deleted.
            </template>
            <template v-else-if="confirmTarget.kind === 'virtual'">
              This removes the dynamic sidebar view. No physical libraries, tracked items, or files on disk are affected.
            </template>
            <template v-else>
              Remove <span class="font-mono text-foreground">{{ confirmTarget.rf.path }}</span> from this library? Media files on disk are NOT deleted.
            </template>
          </CardDescription>
        </CardHeader>
        <div class="flex justify-end gap-2 border-t p-4 sm:px-6">
          <Button size="sm" variant="ghost" :disabled="deletingConfirm" @click="closeConfirm">
            Cancel
          </Button>
          <Button
            size="sm"
            variant="destructive"
            :disabled="deletingConfirm"
            @click="executeConfirmDelete"
          >
            {{ deletingConfirm ? 'Deleting…' : 'Delete' }}
          </Button>
        </div>
      </Card>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ChevronDown, ChevronRight, Folder, Plus, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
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

export interface LibraryModalRootFolderHealth {
  exists: boolean
  is_dir?: boolean
  readable: boolean
  writable: boolean
  free_bytes: number | null
  total_bytes: number | null
  device_id: number | null
}

export interface LibraryModalRootFolder {
  id: string
  path: string
  is_default: boolean
  health?: LibraryModalRootFolderHealth
}

export interface LibraryModalItem {
  id: string
  name: string
  media_type: string
  default_tier?: string
  default_quality_profile_id?: string | null
  default_quality_profile_name?: string | null
  default_monitor_preset?: string
  default_minimum_availability?: string
  default_use_season_folders?: boolean
  monitor_on_scan?: boolean
  default_tags?: string[]
  enabled?: boolean
  root_folders: LibraryModalRootFolder[]
}

export interface LibraryModalPreset {
  media_type?: 'movies' | 'tv' | 'anime'
  name?: string
  default_tags?: string
}

const props = withDefaults(
  defineProps<{
    mode: 'create' | 'edit' | null
    library?: LibraryModalItem | null
    profiles: QualityProfileOption[]
    preset?: LibraryModalPreset | null
    settingDefaultRfId?: string | null
    externalError?: string | null
  }>(),
  {
    library: null,
    preset: null,
    settingDefaultRfId: null,
    externalError: null,
  },
)

const emit = defineEmits<{
  close: []
  saved: [payload: { message: string; library?: LibraryModalItem }]
  'folders-changed': []
  'set-default-root-folder': [libraryId: string, rfId: string]
  'request-delete-root-folder': [libraryId: string, rf: LibraryModalRootFolder]
}>()

const MEDIA_TYPES = [
  { value: 'movies', label: 'Movies' },
  { value: 'tv', label: 'TV Shows' },
  { value: 'anime', label: 'Anime' },
] as const

const formType = ref('movies')
const formName = ref('')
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

const displayedError = computed(() => modalError.value || props.externalError)

const activeMediaType = computed(() =>
  props.mode === 'edit' && props.library ? props.library.media_type : formType.value,
)

const compatibleProfiles = computed(() =>
  props.profiles.filter(
    (p) => p.media_type === 'any' || p.media_type === activeMediaType.value,
  ),
)

// Reset selected quality profile if switching media type makes it incompatible.
watch(activeMediaType, () => {
  if (
    formProfileId.value &&
    !compatibleProfiles.value.some((p) => p.id === formProfileId.value)
  ) {
    formProfileId.value = ''
  }
})

function normalizeFolderPath(raw: string): string {
  const trimmed = raw.trim()
  if (trimmed === '/' || trimmed === '\\') return trimmed
  if (/^[a-zA-Z]:[\\/]$/.test(trimmed)) return trimmed
  return trimmed.replace(/[\\/]+$/, '')
}

const parsedFormTags = computed(() => {
  const seen = new Set<string>()
  const out: string[] = []
  for (const part of formDefaultTags.value.split(',')) {
    const clean = part.trim().toLowerCase()
    if (clean && !seen.has(clean)) {
      seen.add(clean)
      out.push(clean)
    }
  }
  return out
})

const libScanSummary = computed(() => {
  const parts: string[] = []
  if (activeMediaType.value === 'movies') {
    const opt = MINIMUM_AVAILABILITY_OPTIONS.find((o) => o.value === formMinAvailability.value)
    parts.push(`Min. availability: ${opt?.label ?? formMinAvailability.value}`)
  } else {
    const opt = MONITOR_PRESET_OPTIONS.find((o) => o.value === formMonitorPreset.value)
    parts.push(`Monitor: ${opt?.label ?? formMonitorPreset.value}`)
    parts.push(formUseSeasonFolders.value ? 'Season folders on' : 'Flat folders')
  }
  parts.push(formMonitorOnScan.value ? 'Monitor on scan' : 'Scan unmonitored')
  return parts.join(' · ')
})

const libTagsSummary = computed(() =>
  parsedFormTags.value.length > 0
    ? parsedFormTags.value.map((t) => `#${t}`).join(', ')
    : 'No default tags',
)

function initForm() {
  modalError.value = null
  formFolderInput.value = ''
  stagedFolders.value = []
  showFolderBrowser.value = false
  libOpenScan.value = false

  if (props.mode === 'edit' && props.library) {
    formType.value = props.library.media_type
    formName.value = props.library.name
    formProfileId.value = props.library.default_quality_profile_id ?? ''
    formMonitorOnScan.value = Boolean(props.library.monitor_on_scan)
    formMonitorPreset.value = props.library.default_monitor_preset || 'all'
    formMinAvailability.value = props.library.default_minimum_availability || 'released'
    formUseSeasonFolders.value = props.library.default_use_season_folders ?? true
    formDefaultTags.value = (props.library.default_tags ?? []).join(', ')
    formEnabled.value = props.library.enabled ?? true
    libOpenTags.value = (props.library.default_tags ?? []).length > 0
  } else if (props.mode === 'create') {
    formType.value = props.preset?.media_type ?? 'movies'
    formName.value = props.preset?.name ?? ''
    formProfileId.value = ''
    formMonitorOnScan.value = false
    formMonitorPreset.value = 'all'
    formMinAvailability.value = 'released'
    formUseSeasonFolders.value = true
    formDefaultTags.value = props.preset?.default_tags ?? ''
    formEnabled.value = true
    libOpenTags.value = Boolean(props.preset?.default_tags)
  }
}

watch(
  () => [props.mode, props.library?.id, props.preset?.name, props.preset?.media_type],
  () => {
    if (props.mode) {
      initForm()
    }
  },
  { immediate: true },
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

function folderStatus(health: LibraryModalRootFolderHealth): {
  label: string
  variant: 'success' | 'outline' | 'destructive'
  badgeClass: string
} {
  if (!health.exists || !health.readable) {
    return { label: 'Missing', variant: 'destructive', badgeClass: '' }
  }
  if (!health.writable) {
    return {
      label: 'Read-Only',
      variant: 'outline',
      badgeClass: 'border-amber-500/40 bg-amber-500/10 text-amber-300',
    }
  }
  if (health.free_bytes != null && health.total_bytes != null && health.total_bytes > 0) {
    const pct = Math.min(100, Math.round(((health.total_bytes - health.free_bytes) / health.total_bytes) * 100))
    if (pct >= 90) {
      return {
        label: 'Low Space',
        variant: 'outline',
        badgeClass: 'border-amber-500/40 bg-amber-500/10 text-amber-300',
      }
    }
  }
  return { label: 'Healthy', variant: 'success', badgeClass: '' }
}

function closeModal() {
  if (savingModal.value) return
  showFolderBrowser.value = false
  modalError.value = null
  emit('close')
}

async function handleAddFolder(pathOverride?: string) {
  const path = normalizeFolderPath(pathOverride ?? formFolderInput.value)
  if (!path) return
  modalError.value = null

  if (props.mode === 'create') {
    if (stagedFolders.value.some((p) => normalizeFolderPath(p) === path)) {
      modalError.value = `Folder '${path}' is already staged.`
      return
    }
    stagedFolders.value = [...stagedFolders.value, path]
    formFolderInput.value = ''
    showFolderBrowser.value = false
    return
  }

  if (props.mode === 'edit' && props.library) {
    try {
      await apiFetch(`/api/v1/libraries/${props.library.id}/root-folders`, {
        method: 'POST',
        body: JSON.stringify({
          path,
          is_default: props.library.root_folders.length === 0,
        }),
      })
      formFolderInput.value = ''
      showFolderBrowser.value = false
      emit('folders-changed')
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

  try {
    if (props.mode === 'create') {
      const pending = normalizeFolderPath(formFolderInput.value)
      const rootPaths =
        pending && !stagedFolders.value.some((p) => normalizeFolderPath(p) === pending)
          ? [...stagedFolders.value, pending]
          : [...stagedFolders.value]

      const created = await apiFetch<LibraryModalItem>('/api/v1/libraries', {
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
      emit('saved', {
        message: `Library '${name}' created with ${rootPaths.length} folder(s)`,
        library: created,
      })
      emit('close')
    } else if (props.mode === 'edit' && props.library) {
      const pendingPath = normalizeFolderPath(formFolderInput.value)
      if (pendingPath) {
        await apiFetch(`/api/v1/libraries/${props.library.id}/root-folders`, {
          method: 'POST',
          body: JSON.stringify({
            path: pendingPath,
            is_default: props.library.root_folders.length === 0,
          }),
        })
        // Clear pending input and notify parent immediately so a retry on PATCH failure
        // won't re-POST the same folder and trigger 409 Conflict.
        formFolderInput.value = ''
        emit('folders-changed')
      }

      const updated = await apiFetch<LibraryModalItem>(`/api/v1/libraries/${props.library.id}`, {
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
      emit('saved', {
        message: `Updated library '${name}'`,
        library: updated,
      })
      emit('close')
    }
  } catch (err) {
    modalError.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save library'
  } finally {
    savingModal.value = false
  }
}
</script>

<template>
  <div
    v-if="mode"
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
    @click.self="closeModal"
  >
    <Card
      role="dialog"
      aria-modal="true"
      :aria-label="mode === 'create' ? 'Add Library' : 'Edit Library'"
      class="flex max-h-[90dvh] w-full max-w-2xl flex-col shadow-2xl"
    >
      <CardHeader class="flex-row items-start justify-between gap-3 shrink-0 border-b p-4 sm:p-6">
        <div class="min-w-0">
          <CardTitle class="flex flex-wrap items-center gap-2 text-base">
            <span>{{ mode === 'create' ? 'Add Library' : 'Edit Library' }}</span>
            <Badge
              v-if="mode === 'edit' && library"
              variant="secondary"
              class="text-[10px] uppercase"
            >
              {{ library.media_type }}
            </Badge>
          </CardTitle>
          <CardDescription>
            {{
              mode === 'create'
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
        <div v-if="mode === 'create'" class="space-y-1.5 rounded-lg border bg-muted/20 p-3">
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
                mode === 'create'
                  ? stagedFolders.length
                  : (library?.root_folders.length ?? 0)
              }})
            </Label>
            <span class="text-[11px] text-muted-foreground">
              New imports go to the Default folder
            </span>
          </div>

          <!-- Create mode staged folders -->
          <div
            v-if="mode === 'create' && stagedFolders.length > 0"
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
            v-if="mode === 'edit' && library"
            class="divide-y rounded-md border bg-background"
          >
            <div
              v-for="rf in library.root_folders"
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
                  v-if="rf.health"
                  :variant="folderStatus(rf.health).variant"
                  :class="['shrink-0 font-sans text-[10px]', folderStatus(rf.health).badgeClass]"
                >
                  {{ folderStatus(rf.health).label }}
                </Badge>
              </div>
              <div class="flex items-center gap-2 shrink-0 font-sans">
                <span
                  v-if="rf.health?.free_bytes != null"
                  class="font-mono text-[11px] text-muted-foreground"
                >
                  {{ formatBytes(rf.health.free_bytes) }} free
                </span>
                <Button
                  v-if="!rf.is_default && library.root_folders.length > 1"
                  size="sm"
                  variant="outline"
                  class="h-6 px-2 text-[10px]"
                  :disabled="settingDefaultRfId === rf.id"
                  @click="emit('set-default-root-folder', library.id, rf.id)"
                >
                  Set Default
                </Button>
                <button
                  type="button"
                  class="text-muted-foreground hover:text-destructive cursor-pointer"
                  aria-label="Remove folder"
                  title="Remove folder"
                  @click="emit('request-delete-root-folder', library.id, rf)"
                >
                  <X class="size-3.5" />
                </button>
              </div>
            </div>
            <p
              v-if="library.root_folders.length === 0"
              class="p-3 text-center text-xs text-muted-foreground"
            >
              No folders attached yet.
            </p>
          </div>

          <div class="flex flex-wrap gap-2 pt-0.5">
            <Input
              v-model="formFolderInput"
              placeholder="/data/media/movies"
              class="h-10 sm:h-8 min-w-0 flex-1 font-mono text-base sm:text-xs"
              @keyup.enter="handleAddFolder()"
            />
            <Button size="sm" variant="outline" class="h-10 sm:h-8 text-xs" @click="showFolderBrowser = !showFolderBrowser">
              Browse
            </Button>
            <Button
              size="sm"
              variant="secondary"
              class="h-10 sm:h-8 text-xs"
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
              <label v-if="mode === 'edit'" class="flex items-center gap-2 text-xs cursor-pointer">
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
          v-if="displayedError"
          class="rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive"
        >
          {{ displayedError }}
        </div>
      </CardContent>

      <div class="flex justify-end gap-2 border-t p-4 shrink-0 sm:px-6">
        <Button size="sm" variant="ghost" @click="closeModal">Cancel</Button>
        <Button size="sm" :disabled="savingModal || !formName.trim()" @click="submitModal">
          {{
            savingModal
              ? 'Saving…'
              : mode === 'create'
                ? 'Add Library'
                : 'Save Changes'
          }}
        </Button>
      </div>
    </Card>
  </div>
</template>

<script setup lang="ts">
import {
  CircleCheck,
  Folder,
  KeyRound,
  Library,
  Pencil,
  Play,
  Plus,
  Trash2,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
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

interface RootFolderItem {
  id: string
  path: string
  is_default: boolean
  health: { exists: boolean; readable: boolean; writable: boolean; device_id: number | null }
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
  root_folders: RootFolderItem[]
}

const libraries = ref<LibraryItem[]>([])
const profiles = ref<QualityProfileOption[]>([])
const tmdbConfigured = ref(false)
const tmdbKey = ref('')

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
const formFolderInput = ref('')
const stagedFolders = ref<string[]>([])
const showFolderBrowser = ref(false)
const savingModal = ref(false)
const modalError = ref<string | null>(null)

const scanningId = ref<string | null>(null)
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

const isVideoType = computed(
  () =>
    activeMediaType.value === 'movies' ||
    activeMediaType.value === 'tv' ||
    activeMediaType.value === 'anime',
)

const compatibleProfiles = computed(() =>
  profiles.value.filter(
    (p) => p.media_type === 'any' || p.media_type === activeMediaType.value,
  ),
)

async function load() {
  error.value = null
  try {
    const [libs, meta, profs] = await Promise.all([
      apiFetch<LibraryItem[]>('/api/v1/libraries'),
      apiFetch<{ tmdb_configured: boolean }>('/api/v1/settings/metadata'),
      apiFetch<QualityProfileOption[]>('/api/v1/quality/profiles'),
    ])
    libraries.value = libs
    tmdbConfigured.value = meta.tmdb_configured
    profiles.value = profs
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load libraries'
  }
}

onMounted(load)

async function saveTmdb() {
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/settings/metadata', {
      method: 'PUT',
      body: JSON.stringify({ tmdb_api_key: tmdbKey.value }),
    })
    tmdbKey.value = ''
    notice.value = 'TMDB API key saved (encrypted at rest)'
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save TMDB key'
  }
}

async function testTmdb() {
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/settings/metadata/tmdb/test', {
      method: 'POST',
      body: JSON.stringify({ api_key: tmdbKey.value }),
    })
    notice.value = 'TMDB API key verified!'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'TMDB test failed'
  }
}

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
  formFolderInput.value = ''
  stagedFolders.value = []
  showFolderBrowser.value = false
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
  formFolderInput.value = ''
  stagedFolders.value = []
  showFolderBrowser.value = false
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

async function removeExistingFolder(rf: RootFolderItem) {
  if (!editingLibrary.value) return
  modalError.value = null
  try {
    await apiFetch(`/api/v1/libraries/${editingLibrary.value.id}/root-folders/${rf.id}`, {
      method: 'DELETE',
    })
    await load()
  } catch (err) {
    modalError.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove folder'
  }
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

async function deleteLibrary(lib: LibraryItem) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/libraries/${lib.id}`, { method: 'DELETE' })
    notice.value = `Deleted library '${lib.name}'`
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete library'
  }
}

async function scanLibrary(lib: LibraryItem) {
  error.value = null
  notice.value = null
  scanningId.value = lib.id
  try {
    const res = await apiFetch<{ items_discovered: number; files_indexed: number }>(
      `/api/v1/libraries/${lib.id}/scan`,
      { method: 'POST' },
    )
    notice.value = `Scan complete for '${lib.name}': ${res.items_discovered} title(s), ${res.files_indexed} file(s)`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Scan failed'
  } finally {
    scanningId.value = null
  }
}
</script>

<template>
  <div class="space-y-6">
    <div
      v-if="notice"
      class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-300"
    >
      <CircleCheck class="size-4" />
      {{ notice }}
    </div>
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
    >
      {{ error }}
    </div>

    <!-- TMDB Metadata -->
    <Card>
      <CardHeader>
        <CardTitle class="flex items-center gap-2">
          <KeyRound class="size-4" />
          Metadata (TMDB)
          <Badge v-if="tmdbConfigured" variant="success" class="text-[10px]">Configured</Badge>
        </CardTitle>
        <CardDescription>
          Used to fetch posters, overviews, and unify multi-version titles across libraries.
        </CardDescription>
      </CardHeader>
      <CardContent class="flex flex-wrap gap-2">
        <Input
          v-model="tmdbKey"
          type="password"
          placeholder="Paste TMDB v3 API key or v4 Read Access Token"
          class="max-w-md"
        />
        <Button size="sm" variant="outline" :disabled="!tmdbKey.trim()" @click="testTmdb">
          Test Key
        </Button>
        <Button size="sm" :disabled="!tmdbKey.trim()" @click="saveTmdb">Save Key</Button>
      </CardContent>
    </Card>

    <!-- Configured Libraries -->
    <Card>
      <CardHeader class="flex-row flex-wrap items-start justify-between gap-3 space-y-0">
        <div>
          <CardTitle class="flex items-center gap-2">
            <Library class="size-4" />
            Libraries ({{ libraries.length }})
          </CardTitle>
          <CardDescription>
            Connect one or more root folders per library, manage optional defaults, or run a disk scan.
          </CardDescription>
        </div>
        <Button size="sm" @click="openCreateModal">
          <Plus class="size-3.5" />
          Add Library
        </Button>
      </CardHeader>

      <CardContent>
        <div v-if="libraries.length > 0" class="divide-y rounded-md border">
          <div
            v-for="lib in libraries"
            :key="lib.id"
            class="flex flex-wrap items-start justify-between gap-3 p-3.5"
          >
            <div class="space-y-1.5">
              <div class="flex flex-wrap items-center gap-2 text-sm font-medium">
                <span>{{ lib.name }}</span>
                <Badge variant="secondary" class="text-[10px] uppercase">{{ lib.media_type }}</Badge>
                <Badge variant="outline" class="text-[10px]">
                  {{ lib.default_quality_profile_name ? `Default: ${lib.default_quality_profile_name}` : 'Profile: Match on scan' }}
                </Badge>
                <Badge
                  :variant="lib.monitor_on_scan ? 'success' : 'outline'"
                  class="text-[10px]"
                >
                  {{ lib.monitor_on_scan ? 'Monitor on scan' : 'Unmonitored on scan' }}
                </Badge>
              </div>

              <div class="space-y-1">
                <div
                  v-for="rf in lib.root_folders"
                  :key="rf.id"
                  class="flex items-center gap-2 font-mono text-xs text-muted-foreground"
                >
                  <Folder class="size-3.5 shrink-0 opacity-70" />
                  <span>{{ rf.path }}</span>
                  <Badge
                    :variant="rf.health.exists && rf.health.readable ? 'success' : 'destructive'"
                    class="text-[10px]"
                  >
                    {{ rf.health.exists && rf.health.readable ? 'OK' : 'Missing' }}
                  </Badge>
                </div>
                <p v-if="lib.root_folders.length === 0" class="text-xs text-amber-400">
                  No folders attached yet. Click Edit to add one.
                </p>
              </div>
            </div>

            <div class="flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                variant="outline"
                :disabled="scanningId === lib.id || lib.root_folders.length === 0"
                @click="scanLibrary(lib)"
              >
                <Play class="size-3.5" />
                {{ scanningId === lib.id ? 'Scanning…' : 'Scan' }}
              </Button>
              <Button size="sm" variant="outline" @click="openEditModal(lib)">
                <Pencil class="size-3.5" />
                Edit
              </Button>
              <Button size="icon" variant="ghost" title="Delete library" @click="deleteLibrary(lib)">
                <Trash2 class="size-4 text-destructive" />
              </Button>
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

    <!-- Unified Add / Edit Library Modal -->
    <div
      v-if="modalMode"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
      @click.self="closeModal"
    >
      <Card class="max-h-[90vh] w-full max-w-xl overflow-y-auto shadow-2xl">
        <CardHeader class="flex-row items-start justify-between gap-3">
          <div>
            <CardTitle class="flex items-center gap-2 text-base">
              {{ modalMode === 'create' ? 'Add Library' : 'Edit Library' }}
              <Badge v-if="modalMode === 'edit' && editingLibrary" variant="secondary" class="text-[10px] uppercase">
                {{ editingLibrary.media_type }}
              </Badge>
            </CardTitle>
            <CardDescription>
              {{
                modalMode === 'create'
                  ? 'Attach one or more folders. Default Quality Profile is optional — leave unset to match existing files on scan.'
                  : 'Update library name, scan behavior, optional defaults, and attached folders.'
              }}
            </CardDescription>
          </div>
          <Button size="icon" variant="ghost" @click="closeModal">
            <X class="size-4" />
          </Button>
        </CardHeader>

        <CardContent class="space-y-4">
          <div class="grid gap-3" :class="modalMode === 'create' ? 'sm:grid-cols-2' : 'sm:grid-cols-2'">
            <div v-if="modalMode === 'create'" class="space-y-1">
              <Label class="text-xs">Media Type</Label>
              <select
                v-model="formType"
                class="flex h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
              >
                <option value="movies">Movies</option>
                <option value="tv">TV Shows</option>
                <option value="anime">Anime</option>
                <option value="music">Music</option>
                <option value="audiobooks">Audiobooks</option>
                <option value="books">Books</option>
              </select>
            </div>

            <div class="space-y-1">
              <Label class="text-xs">Library Name</Label>
              <Input
                v-model="formName"
                placeholder="e.g. Movies or 4K Movies"
                class="h-9 text-sm"
              />
            </div>

            <div class="space-y-1" :class="modalMode === 'create' ? 'sm:col-span-2' : ''">
              <Label class="text-xs">Default Quality Profile (Optional)</Label>
              <select
                v-model="formProfileId"
                class="flex h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
              >
                <option value="">None (Match existing files on scan)</option>
                <option v-for="p in compatibleProfiles" :key="p.id" :value="p.id">
                  {{ p.name }}
                </option>
              </select>
            </div>
          </div>

          <!-- Folders Section (Multi-Folder in Create & Edit) -->
          <div class="space-y-2 border-t pt-3">
            <Label class="text-xs">
              Folders ({{
                modalMode === 'create'
                  ? stagedFolders.length
                  : (editingLibrary?.root_folders.length ?? 0)
              }})
            </Label>

            <!-- Create mode staged folders -->
            <div
              v-if="modalMode === 'create' && stagedFolders.length > 0"
              class="divide-y rounded-md border"
            >
              <div
                v-for="path in stagedFolders"
                :key="path"
                class="flex items-center justify-between gap-2 px-3 py-2 font-mono text-xs"
              >
                <div class="flex items-center gap-2 min-w-0">
                  <Folder class="size-3.5 shrink-0 text-muted-foreground" />
                  <span class="truncate">{{ path }}</span>
                </div>
                <button
                  type="button"
                  class="text-muted-foreground hover:text-destructive cursor-pointer"
                  title="Remove folder"
                  @click="removeStagedFolder(path)"
                >
                  <X class="size-3.5" />
                </button>
              </div>
            </div>

            <!-- Edit mode existing folders -->
            <div
              v-if="modalMode === 'edit' && editingLibrary"
              class="divide-y rounded-md border"
            >
              <div
                v-for="rf in editingLibrary.root_folders"
                :key="rf.id"
                class="flex items-center justify-between gap-2 px-3 py-2 font-mono text-xs"
              >
                <div class="flex items-center gap-2 min-w-0">
                  <Folder class="size-3.5 shrink-0 text-muted-foreground" />
                  <span class="truncate">{{ rf.path }}</span>
                  <Badge
                    :variant="rf.health.exists && rf.health.readable ? 'success' : 'destructive'"
                    class="shrink-0 text-[10px]"
                  >
                    {{ rf.health.exists && rf.health.readable ? 'OK' : 'Missing' }}
                  </Badge>
                </div>
                <button
                  type="button"
                  class="text-muted-foreground hover:text-destructive cursor-pointer"
                  title="Remove folder"
                  @click="removeExistingFolder(rf)"
                >
                  <X class="size-3.5" />
                </button>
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
                class="h-8 min-w-[200px] flex-1 font-mono text-xs"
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

          <!-- Scan & Lifecycle Options -->
          <div v-if="isVideoType" class="grid gap-3 border-t pt-3 sm:grid-cols-2">
            <div v-if="activeMediaType === 'movies'" class="space-y-1">
              <Label class="text-xs text-muted-foreground">Default Min. Availability</Label>
              <select
                v-model="formMinAvailability"
                class="flex h-8 w-full rounded-md border border-input bg-background px-2 text-xs"
              >
                <option v-for="opt in MINIMUM_AVAILABILITY_OPTIONS" :key="opt.value" :value="opt.value">
                  {{ opt.label }}
                </option>
              </select>
            </div>
            <template v-else>
              <div class="space-y-1">
                <Label class="text-xs text-muted-foreground">Default Monitor Preset</Label>
                <select
                  v-model="formMonitorPreset"
                  class="flex h-8 w-full rounded-md border border-input bg-background px-2 text-xs"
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
            </template>

            <div class="flex items-end pb-1">
              <label class="flex items-center gap-2 text-xs cursor-pointer">
                <input v-model="formMonitorOnScan" type="checkbox" class="accent-primary" />
                Monitor newly scanned items
              </label>
            </div>
          </div>

          <div
            v-if="modalError"
            class="rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive"
          >
            {{ modalError }}
          </div>

          <div class="flex justify-end gap-2 pt-1">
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
        </CardContent>
      </Card>
    </div>
  </div>
</template>

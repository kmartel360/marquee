<script setup lang="ts">
import { Layers, LoaderCircle, Plus, Trash2, TriangleAlert, X } from 'lucide-vue-next'
import { computed, onMounted, ref, watch } from 'vue'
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
  SERIES_TYPE_OPTIONS,
  type SearchLibraryItem,
  type SearchLibraryOption,
} from '@/lib/search'

export interface AddMediaCandidate {
  tmdb_id: number
  media_type: string
  title: string
  year: number | null
  poster_url?: string | null
  overview?: string | null
}

interface DraftTarget {
  key: string
  library_id: string
  root_folder_id: string
  quality_profile_id: string
  monitored: boolean
  monitor_preset: string
  edition: string
}

const EDITION_PRESETS = ['Extended', "Director's Cut", 'IMAX', 'Unrated', 'Theatrical'] as const
const LAST_PROFILE_KEY = 'marquee.last_quality_profile_id'

const props = defineProps<{
  target: AddMediaCandidate | null
  libraries?: SearchLibraryOption[]
}>()

const emit = defineEmits<{
  close: []
  added: [item: SearchLibraryItem]
}>()

const localLibraries = ref<SearchLibraryOption[]>([])
const profiles = ref<QualityProfileOption[]>([])
const addAsMediaType = ref<'movies' | 'tv' | 'anime'>('movies')
const targets = ref<DraftTarget[]>([])
const minimumAvailability = ref('released')
const seriesType = ref('standard')
const useSeasonFolders = ref(true)
const tagsInput = ref('')
const searchOnAdd = ref(false)
const adding = ref(false)
const addError = ref<string | null>(null)

const effectiveLibraries = computed(() =>
  props.libraries && props.libraries.length > 0 ? props.libraries : localLibraries.value,
)

const matchingLibraries = computed(() =>
  effectiveLibraries.value.filter((l) => l.media_type === addAsMediaType.value),
)

const compatibleProfiles = computed(() =>
  profiles.value.filter(
    (p) => p.media_type === 'any' || p.media_type === addAsMediaType.value,
  ),
)

const isMovie = computed(() => addAsMediaType.value === 'movies')

function getSavedLastProfileId(): string {
  try {
    return typeof localStorage !== 'undefined' ? (localStorage.getItem(LAST_PROFILE_KEY) ?? '') : ''
  } catch {
    return ''
  }
}

function saveLastProfileId(id: string) {
  try {
    if (typeof localStorage !== 'undefined' && id) {
      localStorage.setItem(LAST_PROFILE_KEY, id)
    }
  } catch {
    // ignore storage errors
  }
}

function rootFoldersFor(libId: string) {
  return matchingLibraries.value.find((l) => l.id === libId)?.root_folders ?? []
}

function profileNameFor(pid: string): string {
  return profiles.value.find((p) => p.id === pid)?.name ?? 'Select Profile'
}

function defaultProfileFor(lib: SearchLibraryOption | undefined): string {
  if (lib?.default_quality_profile_id) return lib.default_quality_profile_id
  const pool = compatibleProfiles.value
  const last = getSavedLastProfileId()
  if (last && pool.some((p) => p.id === last)) return last
  const hd = pool.find((p) => p.name.toLowerCase().includes('hd-1080p'))
  return hd?.id ?? pool[0]?.id ?? ''
}

function makeDraftForLibrary(lib: SearchLibraryOption): DraftTarget {
  const rfs = lib.root_folders ?? []
  const defaultRf = rfs.find((r) => r.is_default) ?? rfs[0]
  return {
    key: `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
    library_id: lib.id,
    root_folder_id: defaultRf?.id ?? '',
    quality_profile_id: defaultProfileFor(lib),
    monitored: true,
    monitor_preset: lib.default_monitor_preset || 'all',
    edition: '',
  }
}

function initFromTarget() {
  if (!props.target) return
  addError.value = null
  tagsInput.value = ''
  searchOnAdd.value = false
  addAsMediaType.value =
    props.target.media_type === 'movies'
      ? 'movies'
      : props.target.media_type === 'anime'
        ? 'anime'
        : 'tv'
  seriesType.value = addAsMediaType.value === 'anime' ? 'anime' : 'standard'
  resetTargetsForCurrentType()
}

function resetTargetsForCurrentType() {
  const matching = matchingLibraries.value
  if (matching.length > 0) {
    const first = matching[0]
    minimumAvailability.value = first.default_minimum_availability || 'released'
    useSeasonFolders.value = first.default_use_season_folders ?? true
    targets.value = [makeDraftForLibrary(first)]
  } else {
    targets.value = []
  }
}

function setMediaType(mt: 'movies' | 'tv' | 'anime') {
  addAsMediaType.value = mt
  seriesType.value = mt === 'anime' ? 'anime' : 'standard'
  resetTargetsForCurrentType()
}

function onLibraryChange(draft: DraftTarget) {
  const lib = matchingLibraries.value.find((l) => l.id === draft.library_id)
  if (!lib) return
  const rfs = lib.root_folders ?? []
  const defaultRf = rfs.find((r) => r.is_default) ?? rfs[0]
  draft.root_folder_id = defaultRf?.id ?? ''
  if (lib.default_quality_profile_id) {
    draft.quality_profile_id = lib.default_quality_profile_id
  }
  draft.monitor_preset = lib.default_monitor_preset || 'all'
}

function addAnotherTarget() {
  const usedLibIds = new Set(targets.value.map((t) => t.library_id))
  const unusedLib = matchingLibraries.value.find((l) => !usedLibIds.has(l.id))
  const lib = unusedLib ?? matchingLibraries.value[0]
  if (!lib) return
  const draft = makeDraftForLibrary(lib)
  if (!unusedLib || !lib.default_quality_profile_id) {
    const usedProfiles = new Set(targets.value.map((t) => t.quality_profile_id))
    const altProfile = compatibleProfiles.value.find((p) => !usedProfiles.has(p.id))
    if (altProfile) {
      draft.quality_profile_id = altProfile.id
    }
  }
  targets.value.push(draft)
}

function removeTarget(index: number) {
  if (targets.value.length <= 1) return
  targets.value.splice(index, 1)
}

const sameFolderCollisionWarning = computed(() => {
  const seen = new Set<string>()
  for (const t of targets.value) {
    const k = `${t.library_id}::${t.root_folder_id}`
    if (seen.has(k)) return true
    seen.add(k)
  }
  return false
})

async function loadOptions() {
  try {
    const [libsRes, profRes] = await Promise.all([
      props.libraries && props.libraries.length > 0
        ? Promise.resolve(props.libraries)
        : apiFetch<SearchLibraryOption[]>('/api/v1/libraries'),
      apiFetch<QualityProfileOption[]>('/api/v1/quality/profiles'),
    ])
    localLibraries.value = libsRes
    profiles.value = profRes
    if (props.target && targets.value.length === 0) {
      initFromTarget()
    } else {
      for (const t of targets.value) {
        if (!t.quality_profile_id) {
          const lib = matchingLibraries.value.find((l) => l.id === t.library_id)
          t.quality_profile_id = defaultProfileFor(lib)
        }
      }
    }
  } catch {
    // ignore permission errors
  }
}

async function confirmAdd() {
  if (!props.target) return
  if (targets.value.length === 0) {
    addError.value = 'Create a library with a root folder in Settings → Libraries first.'
    return
  }

  const missingRf = targets.value.find((t) => !t.root_folder_id)
  if (missingRf) {
    const libName =
      matchingLibraries.value.find((l) => l.id === missingRf.library_id)?.name ?? 'Selected library'
    addError.value = `${libName} has no root folder configured. Add one in Settings → Libraries.`
    return
  }

  const missingProfile = targets.value.find((t) => !t.quality_profile_id)
  if (missingProfile) {
    addError.value = 'Choose a Quality Profile for each version target.'
    return
  }

  saveLastProfileId(targets.value[0].quality_profile_id)
  adding.value = true
  addError.value = null
  try {
    const tags = tagsInput.value
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)

    const created = await apiFetch<SearchLibraryItem>('/api/v1/library/items', {
      method: 'POST',
      body: JSON.stringify({
        media_type: addAsMediaType.value,
        tmdb_id: props.target.tmdb_id,
        minimum_availability: isMovie.value ? minimumAvailability.value : undefined,
        series_type: !isMovie.value ? seriesType.value : undefined,
        use_season_folders: !isMovie.value ? useSeasonFolders.value : undefined,
        tags,
        search_on_add: searchOnAdd.value,
        targets: targets.value.map((t) => ({
          library_id: t.library_id,
          root_folder_id: t.root_folder_id || undefined,
          quality_profile_id: t.quality_profile_id,
          monitored: t.monitored,
          monitor_preset: !isMovie.value ? t.monitor_preset : 'all',
          edition: isMovie.value && t.edition.trim() ? t.edition.trim() : undefined,
        })),
      }),
    })

    emit('added', created)
  } catch (err) {
    addError.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add title'
  } finally {
    adding.value = false
  }
}

onMounted(loadOptions)
watch(
  () => props.target,
  (val) => {
    if (val) initFromTarget()
  },
  { immediate: true },
)
</script>

<template>
  <div
    v-if="target"
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
    @click.self="emit('close')"
  >
    <Card class="max-h-[90vh] w-full max-w-xl overflow-y-auto shadow-2xl">
      <CardHeader class="flex-row items-start justify-between gap-3">
        <div class="flex min-w-0 items-start gap-3">
          <img
            v-if="target.poster_url"
            :src="target.poster_url"
            :alt="target.title"
            class="h-16 w-11 shrink-0 rounded border object-cover"
          />
          <div class="min-w-0">
            <CardTitle class="truncate text-base">
              Add {{ target.title }}
              <span v-if="target.year" class="font-normal text-muted-foreground">
                ({{ target.year }})
              </span>
            </CardTitle>
            <CardDescription class="mt-0.5">
              Choose a library, quality profile, and monitoring options. Add multiple versions (e.g. 1080p + 4K) if desired.
            </CardDescription>
          </div>
        </div>
        <Button size="icon" variant="ghost" @click="emit('close')">
          <X class="size-4" />
        </Button>
      </CardHeader>

      <CardContent class="space-y-4">
        <!-- TV vs Anime toggle -->
        <div v-if="target.media_type !== 'movies'" class="space-y-1.5">
          <Label class="text-xs text-muted-foreground">Library Type</Label>
          <div class="flex gap-2">
            <button
              type="button"
              class="rounded-md border px-3 py-1.5 text-xs font-medium transition-colors cursor-pointer"
              :class="
                addAsMediaType === 'tv'
                  ? 'border-primary bg-primary text-primary-foreground'
                  : 'bg-background text-muted-foreground hover:text-foreground'
              "
              @click="setMediaType('tv')"
            >
              TV Shows
            </button>
            <button
              type="button"
              class="rounded-md border px-3 py-1.5 text-xs font-medium transition-colors cursor-pointer"
              :class="
                addAsMediaType === 'anime'
                  ? 'border-primary bg-primary text-primary-foreground'
                  : 'bg-background text-muted-foreground hover:text-foreground'
              "
              @click="setMediaType('anime')"
            >
              Anime
            </button>
          </div>
        </div>

        <!-- Version Targets Builder -->
        <div class="space-y-2.5">
          <div class="flex items-center justify-between">
            <Label class="flex items-center gap-1.5 text-xs font-semibold uppercase tracking-wider text-muted-foreground">
              <Layers class="size-3.5" />
              Versions ({{ targets.length }})
            </Label>
            <Button
              v-if="matchingLibraries.length > 0"
              size="sm"
              variant="outline"
              class="h-7 text-xs"
              @click="addAnotherTarget"
            >
              <Plus class="size-3" />
              Add Version
            </Button>
          </div>

          <div
            v-if="matchingLibraries.length === 0"
            class="rounded-md border border-dashed p-4 text-center text-xs text-muted-foreground"
          >
            No <span class="font-medium text-foreground">{{ addAsMediaType }}</span> libraries configured yet.
            <RouterLink
              to="/settings/libraries"
              class="ml-1 font-medium text-foreground underline underline-offset-2"
              @click="emit('close')"
            >
              Create a library in Settings → Libraries
            </RouterLink>
            first.
          </div>

          <div v-else class="space-y-3">
            <div
              v-for="(draft, idx) in targets"
              :key="draft.key"
              class="space-y-3 rounded-lg border bg-background/50 p-3"
            >
              <div class="flex items-center justify-between gap-2">
                <Badge variant="secondary" class="text-[10px]">
                  {{ profileNameFor(draft.quality_profile_id) }}{{ draft.edition.trim() ? ` · ${draft.edition.trim()}` : '' }}
                </Badge>
                <div class="flex items-center gap-3">
                  <label class="flex items-center gap-1.5 text-xs cursor-pointer">
                    <input v-model="draft.monitored" type="checkbox" class="accent-primary" />
                    Monitored
                  </label>
                  <Button
                    v-if="targets.length > 1"
                    size="icon"
                    variant="ghost"
                    class="size-6"
                    @click="removeTarget(idx)"
                  >
                    <Trash2 class="size-3.5 text-destructive" />
                  </Button>
                </div>
              </div>

              <div class="grid gap-2.5 sm:grid-cols-2">
                <div class="space-y-1">
                  <Label class="text-[11px] text-muted-foreground">Library</Label>
                  <select
                    v-model="draft.library_id"
                    class="flex h-8 w-full rounded-md border border-input bg-background px-2 text-xs"
                    @change="onLibraryChange(draft)"
                  >
                    <option v-for="lib in matchingLibraries" :key="lib.id" :value="lib.id">
                      {{ lib.name }}
                    </option>
                  </select>
                </div>

                <div class="space-y-1">
                  <Label class="text-[11px] text-muted-foreground">Quality Profile</Label>
                  <select
                    v-model="draft.quality_profile_id"
                    class="flex h-8 w-full rounded-md border border-input bg-background px-2 text-xs"
                  >
                    <option v-for="p in compatibleProfiles" :key="p.id" :value="p.id">
                      {{ p.name }}
                    </option>
                  </select>
                </div>

                <div v-if="rootFoldersFor(draft.library_id).length !== 1" class="space-y-1 sm:col-span-2">
                  <Label class="text-[11px] text-muted-foreground">Root Folder</Label>
                  <select
                    v-model="draft.root_folder_id"
                    class="flex h-8 w-full rounded-md border border-input bg-background px-2 font-mono text-[11px]"
                  >
                    <option v-if="rootFoldersFor(draft.library_id).length === 0" value="">
                      (No root folder configured)
                    </option>
                    <option
                      v-for="rf in rootFoldersFor(draft.library_id)"
                      :key="rf.id"
                      :value="rf.id"
                    >
                      {{ rf.path }}
                    </option>
                  </select>
                </div>

                <div v-if="isMovie" class="space-y-1.5 sm:col-span-2">
                  <div class="flex items-center justify-between">
                    <Label class="text-[11px] text-muted-foreground">Edition (optional)</Label>
                    <div class="flex flex-wrap gap-1">
                      <button
                        v-for="preset in EDITION_PRESETS"
                        :key="preset"
                        type="button"
                        class="rounded border px-1.5 py-0.5 text-[10px] transition-colors cursor-pointer"
                        :class="
                          draft.edition === preset
                            ? 'border-primary bg-primary text-primary-foreground'
                            : 'bg-background text-muted-foreground hover:text-foreground'
                        "
                        @click="draft.edition = draft.edition === preset ? '' : preset"
                      >
                        {{ preset }}
                      </button>
                    </div>
                  </div>
                  <Input
                    v-model="draft.edition"
                    class="h-8 text-xs"
                    placeholder="Leave blank for standard, or type custom edition (e.g. Extended Super Cut)"
                  />
                </div>

                <div v-else class="space-y-1 sm:col-span-2">
                  <Label class="text-[11px] text-muted-foreground">Monitor Preset</Label>
                  <select
                    v-model="draft.monitor_preset"
                    class="flex h-8 w-full rounded-md border border-input bg-background px-2 text-xs"
                  >
                    <option
                      v-for="opt in MONITOR_PRESET_OPTIONS"
                      :key="opt.value"
                      :value="opt.value"
                    >
                      {{ opt.label }}
                    </option>
                  </select>
                </div>
              </div>
            </div>
          </div>

          <div
            v-if="sameFolderCollisionWarning"
            class="flex items-start gap-2 rounded-md border border-amber-500/30 bg-amber-500/10 p-2.5 text-[11px] text-amber-300"
          >
            <TriangleAlert class="mt-0.5 size-3.5 shrink-0" />
            <span>
              Multiple versions share the same folder. Make sure your naming template in
              Media Management includes <code>{Quality Full}</code> or <code>{Edition}</code> to
              avoid filename collisions.
            </span>
          </div>
        </div>

        <!-- Item-level Lifecycle Options -->
        <div class="grid gap-3 border-t pt-3 sm:grid-cols-2">
          <div v-if="isMovie" class="space-y-1">
            <Label class="text-xs text-muted-foreground">Minimum Availability</Label>
            <select
              v-model="minimumAvailability"
              class="flex h-8 w-full rounded-md border border-input bg-background px-2 text-xs"
            >
              <option
                v-for="opt in MINIMUM_AVAILABILITY_OPTIONS"
                :key="opt.value"
                :value="opt.value"
              >
                {{ opt.label }}
              </option>
            </select>
          </div>

          <template v-else>
            <div class="space-y-1">
              <Label class="text-xs text-muted-foreground">Series Type</Label>
              <select
                v-model="seriesType"
                class="flex h-8 w-full rounded-md border border-input bg-background px-2 text-xs"
              >
                <option
                  v-for="opt in SERIES_TYPE_OPTIONS"
                  :key="opt.value"
                  :value="opt.value"
                >
                  {{ opt.label }}
                </option>
              </select>
            </div>
            <div class="flex items-end pb-1.5">
              <label class="flex items-center gap-2 text-xs cursor-pointer">
                <input v-model="useSeasonFolders" type="checkbox" class="accent-primary" />
                Use Season Folders
              </label>
            </div>
          </template>

          <div class="space-y-1" :class="isMovie ? '' : 'sm:col-span-2'">
            <Label class="text-xs text-muted-foreground">Tags (comma-separated)</Label>
            <Input v-model="tagsInput" class="h-8 text-xs" placeholder="e.g. hdr, family, anime" />
          </div>
        </div>

        <label class="flex items-center gap-2 text-xs cursor-pointer">
          <input v-model="searchOnAdd" type="checkbox" class="accent-primary" />
          Search for missing media after adding
        </label>

        <div
          v-if="addError"
          class="rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive"
        >
          {{ addError }}
        </div>

        <div class="flex justify-end gap-2 pt-1">
          <Button variant="ghost" size="sm" @click="emit('close')">Cancel</Button>
          <Button size="sm" :disabled="adding || targets.length === 0" @click="confirmAdd">
            <LoaderCircle v-if="adding" class="size-3.5 animate-spin" />
            {{ adding ? 'Adding…' : 'Add to Library' }}
          </Button>
        </div>
      </CardContent>
    </Card>
  </div>
</template>

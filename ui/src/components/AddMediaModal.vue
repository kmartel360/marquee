<script setup lang="ts">
import {
  ArrowLeft,
  Check,
  Film,
  Layers,
  LoaderCircle,
  Plus,
  Search,
  Sparkles,
  Star,
  Trash2,
  TriangleAlert,
  Tv,
  X,
} from 'lucide-vue-next'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRouter } from 'vue-router'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'
import {
  type DiscoverSearchItem,
  MINIMUM_AVAILABILITY_OPTIONS,
  MONITOR_PRESET_OPTIONS,
  type QualityProfileOption,
  SERIES_TYPE_OPTIONS,
  type SearchLibraryItem,
  type SearchLibraryOption,
  unifiedSearch,
} from '@/lib/search'
import { useAuthStore } from '@/stores/auth'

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
  open?: boolean
  target?: AddMediaCandidate | null
  libraries?: SearchLibraryOption[]
  defaultMediaType?: 'movies' | 'tv' | 'anime'
  defaultLibraryId?: string
  defaultQualityProfileId?: string
  defaultMinimumAvailability?: string
}>()

const emit = defineEmits<{
  close: []
  added: [item: SearchLibraryItem]
}>()

const { t, te } = useI18n()
const router = useRouter()
const auth = useAuthStore()
const canSearchOnAdd = computed(
  () => auth.user?.permissions.includes('queue.manage') ?? false,
)

// Shared modal & options state
const localLibraries = ref<SearchLibraryOption[]>([])
const profiles = ref<QualityProfileOption[]>([])
const selectedCandidate = ref<AddMediaCandidate | null>(null)

// Stage 1: TMDB Search state
const searchMediaType = ref<'movies' | 'tv' | 'anime'>('movies')
const searchQuery = ref('')
const searchResults = ref<DiscoverSearchItem[]>([])
const searching = ref(false)
const hasSearched = ref(false)
const searchError = ref<string | null>(null)
const tmdbConfigured = ref(true)
const tmdbError = ref<string | null>(null)
const searchInputRef = ref<HTMLInputElement | null>(null)

let debounceTimer: ReturnType<typeof setTimeout> | null = null
let abortController: AbortController | null = null
let previousBodyOverflow: string | null = null

// Stage 2: Configure & Add state
const addAsMediaType = ref<'movies' | 'tv' | 'anime'>('movies')
const targets = ref<DraftTarget[]>([])
const minimumAvailability = ref('released')
const seriesType = ref('standard')
const useSeasonFolders = ref(true)
const tagsInput = ref('')
const searchOnAdd = ref(false)
const adding = ref(false)
const addError = ref<string | null>(null)

const isVisible = computed(() => Boolean(props.target || props.open))
const activeTarget = computed<AddMediaCandidate | null>(() => props.target ?? selectedCandidate.value)
const canGoBackToSearch = computed(() => !props.target && selectedCandidate.value !== null)

const effectiveLibraries = computed(() =>
  props.libraries && props.libraries.length > 0 ? props.libraries : localLibraries.value,
)

const defaultLibrary = computed(() =>
  props.defaultLibraryId
    ? (effectiveLibraries.value.find((l) => l.id === props.defaultLibraryId) ?? null)
    : null,
)

const showAnimeSearchOption = computed(
  () =>
    props.defaultMediaType === 'anime' ||
    effectiveLibraries.value.some((l) => l.enabled !== false && l.media_type === 'anime'),
)

const searchTypeOptions = computed(() => {
  const opts: { value: 'movies' | 'tv' | 'anime'; label: string }[] = [
    { value: 'movies', label: t('common.movies') },
    { value: 'tv', label: t('common.tvShows') },
  ]
  if (showAnimeSearchOption.value) {
    opts.push({ value: 'anime', label: t('common.anime') })
  }
  return opts
})

const searchModalTitle = computed(() => {
  if (defaultLibrary.value && defaultLibrary.value.media_type === searchMediaType.value) {
    return t('addMedia.addToLibraryName', { name: defaultLibrary.value.name })
  }
  if (searchMediaType.value === 'tv') return t('addMedia.addTvShow')
  if (searchMediaType.value === 'anime') return t('addMedia.addAnime')
  return t('addMedia.addMovie')
})

const searchPlaceholder = computed(() => {
  if (searchMediaType.value === 'tv') return t('addMedia.searchTvPlaceholder')
  if (searchMediaType.value === 'anime') return t('addMedia.searchAnimePlaceholder')
  return t('addMedia.searchMoviesPlaceholder')
})

const matchingLibraries = computed(() =>
  effectiveLibraries.value.filter(
    (l) => l.enabled !== false && l.media_type === addAsMediaType.value,
  ),
)

const hasMonitoredTarget = computed(() => targets.value.some((draft) => draft.monitored))
watch(hasMonitoredTarget, (hasMon) => {
  if (!hasMon && searchOnAdd.value) {
    searchOnAdd.value = false
  }
})

const compatibleProfiles = computed(() =>
  profiles.value.filter(
    (p) => p.media_type === 'any' || p.media_type === addAsMediaType.value,
  ),
)

const isMovie = computed(() => addAsMediaType.value === 'movies')

function iconForMediaType(mediaType: string) {
  switch (mediaType) {
    case 'tv':
      return Tv
    case 'anime':
      return Sparkles
    default:
      return Film
  }
}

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
  return profiles.value.find((p) => p.id === pid)?.name ?? t('addMedia.selectProfile')
}

function translateMonitorPreset(value: string, fallback: string): string {
  const key = `common.monitorPresets.${value}`
  return te(key) ? t(key) : fallback
}

function translateMinimumAvailability(value: string, fallback: string): string {
  const key = `common.minimumAvailability.${value}`
  return te(key) ? t(key) : fallback
}

function translateSeriesType(value: string, fallback: string): string {
  const key = `common.seriesTypes.${value}`
  return te(key) ? t(key) : fallback
}

function defaultProfileFor(lib: SearchLibraryOption | undefined): string {
  const pool = compatibleProfiles.value
  if (props.defaultQualityProfileId && pool.some((p) => p.id === props.defaultQualityProfileId)) {
    return props.defaultQualityProfileId
  }
  if (lib?.default_quality_profile_id) return lib.default_quality_profile_id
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
  const target = activeTarget.value
  if (!target) return
  addError.value = null
  tagsInput.value = ''
  searchOnAdd.value = false
  addAsMediaType.value =
    target.media_type === 'movies'
      ? 'movies'
      : target.media_type === 'anime'
        ? 'anime'
        : 'tv'
  seriesType.value = addAsMediaType.value === 'anime' ? 'anime' : 'standard'
  resetTargetsForCurrentType()
}

let lastDefaultTagsStr = ''

function resetTargetsForCurrentType() {
  const matching = matchingLibraries.value
  if (matching.length > 0) {
    const preferred =
      (props.defaultLibraryId && matching.find((l) => l.id === props.defaultLibraryId)) ||
      matching[0]
    minimumAvailability.value =
      props.defaultMinimumAvailability || preferred.default_minimum_availability || 'released'
    useSeasonFolders.value = preferred.default_use_season_folders ?? true
    lastDefaultTagsStr = (preferred.default_tags ?? []).join(', ')
    tagsInput.value = lastDefaultTagsStr
    targets.value = [makeDraftForLibrary(preferred)]
  } else {
    lastDefaultTagsStr = ''
    tagsInput.value = ''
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
  draft.quality_profile_id = defaultProfileFor(lib)
  draft.monitor_preset = lib.default_monitor_preset || 'all'
  if (targets.value[0]?.key === draft.key) {
    minimumAvailability.value = lib.default_minimum_availability || 'released'
    useSeasonFolders.value = lib.default_use_season_folders ?? true
    if (tagsInput.value.trim() === lastDefaultTagsStr.trim()) {
      lastDefaultTagsStr = (lib.default_tags ?? []).join(', ')
      tagsInput.value = lastDefaultTagsStr
    }
  }
}

function addAnotherTarget() {
  const usedLibIds = new Set(targets.value.map((draft) => draft.library_id))
  const unusedLib = matchingLibraries.value.find((l) => !usedLibIds.has(l.id))
  const lib = unusedLib ?? matchingLibraries.value[0]
  if (!lib) return
  const draft = makeDraftForLibrary(lib)
  if (!unusedLib || !lib.default_quality_profile_id) {
    const usedProfiles = new Set(targets.value.map((item) => item.quality_profile_id))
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
  for (const draft of targets.value) {
    const k = `${draft.library_id}::${draft.root_folder_id}`
    if (seen.has(k)) return true
    seen.add(k)
  }
  return false
})

let searchSeq = 0

async function runSearch(q: string) {
  abortController?.abort()
  const controller = new AbortController()
  abortController = controller
  const reqId = ++searchSeq
  const reqMediaType = searchMediaType.value
  searching.value = true
  searchError.value = null
  tmdbError.value = null

  try {
    const res = await unifiedSearch(q, {
      mediaType: reqMediaType,
      limit: 12,
      signal: controller.signal,
    })
    if (
      controller.signal.aborted ||
      reqId !== searchSeq ||
      searchQuery.value.trim() !== q ||
      searchMediaType.value !== reqMediaType
    ) {
      return
    }
    searchResults.value = res.discover
    tmdbConfigured.value = res.tmdb_configured
    tmdbError.value = res.tmdb_error
    hasSearched.value = true
  } catch (err) {
    if (controller.signal.aborted || (err instanceof DOMException && err.name === 'AbortError')) {
      return
    }
    if (reqId !== searchSeq) return
    searchError.value = formatApiError(err, 'addMedia.searchFailed')
  } finally {
    if (!controller.signal.aborted && reqId === searchSeq) {
      searching.value = false
    }
  }
}

function scheduleSearch() {
  if (debounceTimer) clearTimeout(debounceTimer)
  const q = searchQuery.value.trim()
  if (q.length < 2) {
    abortController?.abort()
    searching.value = false
    searchError.value = null
    tmdbError.value = null
    searchResults.value = []
    hasSearched.value = false
    return
  }
  searching.value = true
  debounceTimer = setTimeout(() => {
    runSearch(q)
  }, 220)
}

function submitSearchNow() {
  if (debounceTimer) clearTimeout(debounceTimer)
  const q = searchQuery.value.trim()
  if (q.length === 0) return
  runSearch(q)
}

function setSearchMediaType(next: 'movies' | 'tv' | 'anime') {
  if (searchMediaType.value === next) return
  searchMediaType.value = next
  const q = searchQuery.value.trim()
  if (q.length >= 2) {
    if (debounceTimer) clearTimeout(debounceTimer)
    runSearch(q)
  } else {
    searchResults.value = []
    hasSearched.value = false
  }
}

function clearSearchQuery() {
  searchQuery.value = ''
  searchResults.value = []
  searchError.value = null
  tmdbError.value = null
  hasSearched.value = false
  searchInputRef.value?.focus()
}

function selectSearchResult(item: DiscoverSearchItem) {
  if (item.library_item_id) {
    emit('close')
    router.push(`/media/${item.library_item_id}`)
    return
  }
  selectedCandidate.value = {
    tmdb_id: item.tmdb_id,
    media_type: searchMediaType.value === 'anime' ? 'anime' : item.media_type,
    title: item.title,
    year: item.year,
    poster_url: item.poster_url,
    overview: item.overview,
  }
}

function backToSearch() {
  selectedCandidate.value = null
  addError.value = null
  nextTick(() => {
    searchInputRef.value?.focus()
  })
}

let optionsLoaded = false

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
    optionsLoaded = true
    if (activeTarget.value && targets.value.length === 0) {
      initFromTarget()
    } else {
      for (const draft of targets.value) {
        if (!draft.quality_profile_id) {
          const lib = matchingLibraries.value.find((l) => l.id === draft.library_id)
          draft.quality_profile_id = defaultProfileFor(lib)
        }
      }
    }
  } catch {
    // ignore permission errors
  }
}

async function confirmAdd() {
  const target = activeTarget.value
  if (!target) return
  if (targets.value.length === 0) {
    addError.value = t('addMedia.createLibraryFirst')
    return
  }

  const missingRf = targets.value.find((item) => !item.root_folder_id)
  if (missingRf) {
    const libName =
      matchingLibraries.value.find((l) => l.id === missingRf.library_id)?.name ??
      t('addMedia.selectedLibraryFallback')
    addError.value = t('addMedia.missingRootFolder', { library: libName })
    return
  }

  const missingProfile = targets.value.find((item) => !item.quality_profile_id)
  if (missingProfile) {
    addError.value = t('addMedia.missingProfile')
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
        tmdb_id: target.tmdb_id,
        minimum_availability: isMovie.value ? minimumAvailability.value : undefined,
        series_type: !isMovie.value ? seriesType.value : undefined,
        use_season_folders: !isMovie.value ? useSeasonFolders.value : undefined,
        tags,
        search_on_add: canSearchOnAdd.value && searchOnAdd.value,
        targets: targets.value.map((draft) => ({
          library_id: draft.library_id,
          root_folder_id: draft.root_folder_id || undefined,
          quality_profile_id: draft.quality_profile_id,
          monitored: draft.monitored,
          monitor_preset: !isMovie.value ? draft.monitor_preset : 'all',
          edition: isMovie.value && draft.edition.trim() ? draft.edition.trim() : undefined,
        })),
      }),
    })

    emit('added', created)
  } catch (err) {
    addError.value = formatApiError(err, 'addMedia.addFailed')
  } finally {
    adding.value = false
  }
}

function requestClose() {
  if (adding.value) return
  emit('close')
}

function onGlobalKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && isVisible.value) {
    requestClose()
  }
}

function lockBodyScroll() {
  if (typeof document === 'undefined' || previousBodyOverflow !== null) return
  previousBodyOverflow = document.body.style.overflow
  document.body.style.overflow = 'hidden'
}

function unlockBodyScroll() {
  if (typeof document === 'undefined' || previousBodyOverflow === null) return
  document.body.style.overflow = previousBodyOverflow
  previousBodyOverflow = null
}

function resetSearchModalState() {
  selectedCandidate.value = null
  searchQuery.value = ''
  searchResults.value = []
  searchError.value = null
  tmdbError.value = null
  hasSearched.value = false
  searching.value = false
  searchMediaType.value = props.defaultMediaType ?? 'movies'
}

watch(searchQuery, () => {
  if (isVisible.value && !activeTarget.value) {
    scheduleSearch()
  }
})

watch(
  () => props.open,
  (isOpen) => {
    if (isOpen && !props.target) {
      resetSearchModalState()
      if (profiles.value.length === 0) {
        loadOptions()
      }
      nextTick(() => {
        searchInputRef.value?.focus()
      })
    } else if (!isOpen) {
      abortController?.abort()
      if (debounceTimer) clearTimeout(debounceTimer)
    }
  },
  { immediate: true },
)

watch(
  activeTarget,
  (val) => {
    if (val) initFromTarget()
  },
  { immediate: true },
)

watch(
  isVisible,
  (visible) => {
    if (visible) {
      lockBodyScroll()
      if (!optionsLoaded) {
        void loadOptions()
      }
    } else {
      unlockBodyScroll()
    }
  },
  { immediate: true },
)

onMounted(() => {
  window.addEventListener('keydown', onGlobalKeydown)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onGlobalKeydown)
  unlockBodyScroll()
  if (debounceTimer) clearTimeout(debounceTimer)
  abortController?.abort()
})
</script>

<template>
  <div
    v-if="isVisible"
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-3 sm:p-4 backdrop-blur-xs"
  >
    <!-- STAGE 1: SEARCH TMDB -->
    <Card
      v-if="!activeTarget"
      role="dialog"
      aria-modal="true"
      :aria-label="searchModalTitle"
      class="flex max-h-[90dvh] w-full max-w-2xl flex-col overflow-hidden shadow-2xl"
    >
      <CardHeader class="flex shrink-0 flex-row items-start justify-between gap-3 space-y-0 border-b p-4 sm:p-6">
        <div class="min-w-0 space-y-1">
          <CardTitle class="truncate text-base">
            {{ searchModalTitle }}
          </CardTitle>
          <CardDescription>
            {{ t('addMedia.searchDescription') }}
          </CardDescription>
        </div>
        <Button
          size="icon"
          variant="ghost"
          class="size-10 shrink-0 sm:size-8"
          :aria-label="t('addMedia.closeModalAria')"
          @click="requestClose"
        >
          <X class="size-4" />
        </Button>
      </CardHeader>

      <!-- Pinned Search Controls -->
      <div class="shrink-0 space-y-3 border-b bg-muted/20 p-4 sm:px-6">
        <div class="flex flex-col gap-2.5 sm:flex-row sm:items-center">
          <!-- Media Type Segmented Pills -->
          <div
            class="inline-flex max-w-full shrink-0 items-center self-start overflow-x-auto rounded-md border bg-background p-0.5"
            role="tablist"
            :aria-label="t('addMedia.searchMediaTypeAria')"
          >
            <button
              v-for="opt in searchTypeOptions"
              :key="opt.value"
              type="button"
              role="tab"
              :aria-selected="searchMediaType === opt.value"
              class="flex h-10 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded px-3 text-xs font-medium transition-colors sm:h-8"
              :class="
                searchMediaType === opt.value
                  ? 'bg-primary text-primary-foreground'
                  : 'text-muted-foreground hover:text-foreground'
              "
              @click="setSearchMediaType(opt.value)"
            >
              <component :is="iconForMediaType(opt.value)" class="size-3.5" />
              {{ opt.label }}
            </button>
          </div>

          <!-- Live Search Input -->
          <div class="relative min-w-0 flex-1">
            <LoaderCircle
              v-if="searching"
              class="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 animate-spin text-muted-foreground"
            />
            <Search
              v-else
              class="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground"
            />
            <input
              ref="searchInputRef"
              v-model="searchQuery"
              type="search"
              :placeholder="searchPlaceholder"
              :aria-label="t('addMedia.searchTitleAria')"
              class="h-10 w-full rounded-md border border-input bg-background pl-9 pr-9 text-base text-foreground shadow-xs transition-colors placeholder:text-muted-foreground focus-visible:border-ring focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/40 sm:h-9 sm:text-sm [&::-webkit-search-cancel-button]:hidden"
              @keyup.enter="submitSearchNow"
            />
            <button
              v-if="searchQuery.length > 0"
              type="button"
              :aria-label="t('addMedia.clearSearchAria')"
              class="absolute right-1 top-1/2 flex size-9 -translate-y-1/2 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-accent hover:text-foreground sm:size-7"
              @click="clearSearchQuery"
            >
              <X class="size-3.5" />
            </button>
          </div>
        </div>
      </div>

      <!-- Scrollable Results Body -->
      <CardContent class="min-h-0 flex-1 overflow-y-auto p-4 sm:p-6">
        <div
          v-if="searchError"
          class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-xs text-destructive"
        >
          {{ searchError }}
        </div>

        <div
          v-else-if="!tmdbConfigured && hasSearched"
          class="rounded-lg border border-dashed p-6 text-center text-xs text-muted-foreground"
        >
          <p class="font-medium text-foreground">{{ t('addMedia.tmdbNotConfiguredTitle') }}</p>
          <p class="mt-1">
            {{ t('addMedia.tmdbNotConfiguredPrefix') }}
            <RouterLink
              to="/settings/metadata"
              class="font-medium text-foreground underline underline-offset-2"
              @click="requestClose"
            >
              {{ t('addMedia.tmdbNotConfiguredLink') }}
            </RouterLink>
            {{ t('addMedia.tmdbNotConfiguredSuffix') }}
          </p>
        </div>

        <div
          v-else-if="tmdbError"
          class="rounded-md border border-amber-500/30 bg-amber-500/10 p-3 text-xs text-amber-800 dark:text-amber-300"
        >
          {{ t('addMedia.tmdbUnavailable', { error: tmdbError }) }}
        </div>

        <div
          v-else-if="searchQuery.trim().length < 2 && searchResults.length === 0"
          class="flex min-h-48 flex-col items-center justify-center text-center text-muted-foreground"
        >
          <component :is="iconForMediaType(searchMediaType)" class="size-9 opacity-40" />
          <p class="mt-3 text-sm font-medium text-foreground">
            {{
              searchMediaType === 'movies'
                ? t('addMedia.startTypingMovies')
                : searchMediaType === 'anime'
                  ? t('addMedia.startTypingAnime')
                  : t('addMedia.startTypingTv')
            }}
          </p>
          <p class="mt-1 max-w-xs text-xs">
            {{ t('addMedia.startTypingHint') }}
          </p>
        </div>

        <div
          v-else-if="searching && searchResults.length === 0"
          class="flex min-h-48 items-center justify-center gap-2 text-sm text-muted-foreground"
        >
          <LoaderCircle class="size-4 animate-spin" />
          {{ t('addMedia.searchingTmdb') }}
        </div>

        <div
          v-else-if="hasSearched && searchResults.length === 0"
          class="flex min-h-48 flex-col items-center justify-center text-center text-muted-foreground"
        >
          <Search class="size-8 opacity-40" />
          <p class="mt-2.5 text-sm font-medium text-foreground">
            {{
              searchMediaType === 'movies'
                ? t('addMedia.noResultsMovies', { query: searchQuery.trim() })
                : searchMediaType === 'anime'
                  ? t('addMedia.noResultsAnime', { query: searchQuery.trim() })
                  : t('addMedia.noResultsTv', { query: searchQuery.trim() })
            }}
          </p>
          <p class="mt-1 text-xs">
            {{ t('addMedia.noResultsHint') }}
          </p>
        </div>

        <div v-else class="space-y-2">
          <button
            v-for="item in searchResults"
            :key="`${item.media_type}-${item.tmdb_id}`"
            type="button"
            class="flex w-full cursor-pointer items-center gap-3 rounded-lg border bg-background/60 p-2.5 text-left transition-colors hover:border-primary/50 hover:bg-accent/40"
            @click="selectSearchResult(item)"
          >
            <div class="flex h-16 w-11 shrink-0 items-center justify-center overflow-hidden rounded bg-muted">
              <img
                v-if="item.poster_url"
                :src="item.poster_url"
                :alt="item.title"
                class="h-full w-full object-cover"
                loading="lazy"
              />
              <component
                :is="iconForMediaType(searchMediaType)"
                v-else
                class="size-4 text-muted-foreground"
              />
            </div>

            <div class="min-w-0 flex-1 space-y-1">
              <div class="flex items-center gap-1.5">
                <span class="truncate text-sm font-medium text-foreground">{{ item.title }}</span>
                <span v-if="item.year" class="shrink-0 text-xs text-muted-foreground">
                  ({{ item.year }})
                </span>
                <span
                  v-if="item.vote_average"
                  class="inline-flex shrink-0 items-center gap-0.5 text-[11px] text-muted-foreground"
                >
                  <Star class="size-3 fill-amber-400 text-amber-400" />
                  {{ item.vote_average.toFixed(1) }}
                </span>
              </div>
              <p v-if="item.overview" class="line-clamp-2 text-xs text-muted-foreground">
                {{ item.overview }}
              </p>
            </div>

            <div class="shrink-0">
              <Badge
                v-if="item.library_item_id"
                variant="secondary"
                class="gap-1 bg-emerald-500/15 text-[11px] text-emerald-700 dark:text-emerald-400"
              >
                <Check class="size-3" />
                {{ t('addMedia.inLibrary') }}
              </Badge>
              <span
                v-else
                class="inline-flex h-9 items-center gap-1 rounded-md border bg-background px-2.5 text-xs font-medium text-foreground sm:h-8"
              >
                <Plus class="size-3.5" />
                {{ t('addMedia.add') }}
              </span>
            </div>
          </button>
        </div>
      </CardContent>
    </Card>

    <!-- STAGE 2: CONFIGURE & ADD TO LIBRARY -->
    <Card
      v-else
      role="dialog"
      aria-modal="true"
      :aria-label="t('addMedia.addTitle', { title: activeTarget.title })"
      class="flex max-h-[90dvh] w-full max-w-xl flex-col overflow-hidden shadow-2xl"
    >
      <CardHeader class="flex shrink-0 flex-row items-start justify-between gap-3 space-y-0 border-b p-4 sm:p-6">
        <div class="flex min-w-0 items-start gap-2.5 sm:gap-3">
          <Button
            v-if="canGoBackToSearch"
            size="icon"
            variant="ghost"
            class="size-10 shrink-0 sm:size-8"
            :aria-label="t('addMedia.backToSearchAria')"
            @click="backToSearch"
          >
            <ArrowLeft class="size-4" />
          </Button>
          <img
            v-if="activeTarget.poster_url"
            :src="activeTarget.poster_url"
            :alt="activeTarget.title"
            class="h-16 w-11 shrink-0 rounded border object-cover"
          />
          <div class="min-w-0">
            <CardTitle class="truncate text-base">
              {{ t('addMedia.addTitle', { title: activeTarget.title }) }}
              <span v-if="activeTarget.year" class="font-normal text-muted-foreground">
                ({{ activeTarget.year }})
              </span>
            </CardTitle>
            <CardDescription class="mt-0.5">
              {{ t('addMedia.configureDescription') }}
            </CardDescription>
          </div>
        </div>
        <Button
          size="icon"
          variant="ghost"
          class="size-10 shrink-0 sm:size-8"
          :aria-label="t('addMedia.closeConfigureAria')"
          :disabled="adding"
          @click="requestClose"
        >
          <X class="size-4" />
        </Button>
      </CardHeader>

      <CardContent class="min-h-0 flex-1 space-y-4 overflow-y-auto p-4 sm:p-6">
        <!-- TV vs Anime toggle -->
        <div v-if="activeTarget.media_type !== 'movies'" class="space-y-1.5">
          <Label class="text-xs text-muted-foreground">{{ t('addMedia.libraryType') }}</Label>
          <div class="flex gap-2">
            <button
              type="button"
              class="h-10 cursor-pointer rounded-md border px-3 text-xs font-medium transition-colors sm:h-8"
              :class="
                addAsMediaType === 'tv'
                  ? 'border-primary bg-primary text-primary-foreground'
                  : 'bg-background text-muted-foreground hover:text-foreground'
              "
              @click="setMediaType('tv')"
            >
              {{ t('common.tvShows') }}
            </button>
            <button
              type="button"
              class="h-10 cursor-pointer rounded-md border px-3 text-xs font-medium transition-colors sm:h-8"
              :class="
                addAsMediaType === 'anime'
                  ? 'border-primary bg-primary text-primary-foreground'
                  : 'bg-background text-muted-foreground hover:text-foreground'
              "
              @click="setMediaType('anime')"
            >
              {{ t('common.anime') }}
            </button>
          </div>
        </div>

        <!-- Version Targets Builder -->
        <div class="space-y-2.5">
          <div class="flex items-center justify-between gap-2">
            <Label class="flex items-center gap-1.5 text-xs font-semibold uppercase tracking-wider text-muted-foreground">
              <Layers class="size-3.5" />
              {{ t('addMedia.versionsCount', { count: targets.length }) }}
            </Label>
            <Button
              v-if="matchingLibraries.length > 0"
              size="sm"
              variant="outline"
              class="h-10 text-xs sm:h-8"
              @click="addAnotherTarget"
            >
              <Plus class="size-3" />
              {{ t('addMedia.addVersion') }}
            </Button>
          </div>

          <div
            v-if="matchingLibraries.length === 0"
            class="rounded-md border border-dashed p-4 text-center text-xs text-muted-foreground"
          >
            {{ t('addMedia.noLibrariesPrefix') }}
            <span class="font-medium text-foreground">{{ addAsMediaType }}</span>
            {{ t('addMedia.noLibrariesMiddle') }}
            <RouterLink
              to="/settings/libraries"
              class="ml-1 font-medium text-foreground underline underline-offset-2"
              @click="requestClose"
            >
              {{ t('addMedia.noLibrariesLink') }}
            </RouterLink>
            {{ t('addMedia.noLibrariesSuffix') }}
          </div>

          <div v-else class="space-y-3">
            <div
              v-for="(draft, idx) in targets"
              :key="draft.key"
              class="space-y-3 rounded-lg border bg-background/50 p-3"
            >
              <div class="flex flex-wrap items-center justify-between gap-2">
                <Badge variant="secondary" class="max-w-full truncate text-[10px]">
                  {{ profileNameFor(draft.quality_profile_id) }}{{ draft.edition.trim() ? ` · ${draft.edition.trim()}` : '' }}
                </Badge>
                <div class="flex shrink-0 items-center gap-3">
                  <label class="flex min-h-10 sm:min-h-0 cursor-pointer items-center gap-1.5 text-xs">
                    <input v-model="draft.monitored" type="checkbox" class="accent-primary" />
                    {{ t('addMedia.monitored') }}
                  </label>
                  <Button
                    v-if="targets.length > 1"
                    size="icon"
                    variant="ghost"
                    class="size-10 sm:size-8"
                    :aria-label="t('addMedia.removeVersionAria')"
                    @click="removeTarget(idx)"
                  >
                    <Trash2 class="size-3.5 text-destructive" />
                  </Button>
                </div>
              </div>

              <div class="grid gap-2.5 sm:grid-cols-2">
                <div class="min-w-0 space-y-1">
                  <Label :for="`add-lib-${draft.key}`" class="text-[11px] text-muted-foreground">{{ t('addMedia.library') }}</Label>
                  <select
                    :id="`add-lib-${draft.key}`"
                    v-model="draft.library_id"
                    class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-xs"
                    @change="onLibraryChange(draft)"
                  >
                    <option v-for="lib in matchingLibraries" :key="lib.id" :value="lib.id">
                      {{ lib.name }}
                    </option>
                  </select>
                </div>

                <div class="min-w-0 space-y-1">
                  <Label :for="`add-prof-${draft.key}`" class="text-[11px] text-muted-foreground">{{ t('addMedia.qualityProfile') }}</Label>
                  <select
                    :id="`add-prof-${draft.key}`"
                    v-model="draft.quality_profile_id"
                    class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-xs"
                  >
                    <option v-for="p in compatibleProfiles" :key="p.id" :value="p.id">
                      {{ p.name }}
                    </option>
                  </select>
                </div>

                <div v-if="rootFoldersFor(draft.library_id).length !== 1" class="min-w-0 space-y-1 sm:col-span-2">
                  <Label :for="`add-rf-${draft.key}`" class="text-[11px] text-muted-foreground">{{ t('addMedia.rootFolder') }}</Label>
                  <select
                    :id="`add-rf-${draft.key}`"
                    v-model="draft.root_folder_id"
                    class="flex h-10 w-full rounded-md border border-input bg-background px-2 font-mono text-base sm:h-8 sm:text-[11px]"
                  >
                    <option v-if="rootFoldersFor(draft.library_id).length === 0" value="">
                      {{ t('addMedia.noRootFolderOption') }}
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

                <div v-if="isMovie" class="min-w-0 space-y-1.5 sm:col-span-2">
                  <div class="flex flex-wrap items-center justify-between gap-1.5">
                    <Label :for="`add-ed-${draft.key}`" class="text-[11px] text-muted-foreground">{{ t('addMedia.editionLabel') }}</Label>
                    <div class="flex flex-wrap gap-1">
                      <button
                        v-for="preset in EDITION_PRESETS"
                        :key="preset"
                        type="button"
                        class="min-h-9 sm:min-h-0 cursor-pointer rounded border px-2.5 py-1 sm:px-1.5 sm:py-0.5 text-xs sm:text-[10px] transition-colors"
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
                    :id="`add-ed-${draft.key}`"
                    v-model="draft.edition"
                    class="h-10 text-base sm:h-8 sm:text-xs"
                    :placeholder="t('addMedia.editionPlaceholder')"
                  />
                </div>

                <div v-else class="min-w-0 space-y-1 sm:col-span-2">
                  <Label :for="`add-mon-${draft.key}`" class="text-[11px] text-muted-foreground">{{ t('addMedia.monitorPreset') }}</Label>
                  <select
                    :id="`add-mon-${draft.key}`"
                    v-model="draft.monitor_preset"
                    class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-xs"
                  >
                    <option
                      v-for="opt in MONITOR_PRESET_OPTIONS"
                      :key="opt.value"
                      :value="opt.value"
                    >
                      {{ translateMonitorPreset(opt.value, opt.label) }}
                    </option>
                  </select>
                </div>
              </div>
            </div>
          </div>

          <div
            v-if="sameFolderCollisionWarning"
            class="flex items-start gap-2 rounded-md border border-amber-500/30 bg-amber-500/10 p-2.5 text-[11px] text-amber-800 dark:text-amber-300"
          >
            <TriangleAlert class="mt-0.5 size-3.5 shrink-0" />
            <span>
              {{ t('addMedia.sameFolderWarningPrefix') }}
              <code>{Quality Full}</code> {{ t('addMedia.sameFolderWarningOr') }} <code>{Edition}</code>
              {{ t('addMedia.sameFolderWarningSuffix') }}
            </span>
          </div>
        </div>

        <!-- Item-level Lifecycle Options -->
        <div class="grid gap-3 border-t pt-3 sm:grid-cols-2">
          <div v-if="isMovie" class="space-y-1">
            <Label class="text-xs text-muted-foreground">{{ t('addMedia.minimumAvailability') }}</Label>
            <select
              v-model="minimumAvailability"
              class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-xs"
            >
              <option
                v-for="opt in MINIMUM_AVAILABILITY_OPTIONS"
                :key="opt.value"
                :value="opt.value"
              >
                {{ translateMinimumAvailability(opt.value, opt.label) }}
              </option>
            </select>
          </div>

          <template v-else>
            <div class="space-y-1">
              <Label class="text-xs text-muted-foreground">{{ t('addMedia.seriesType') }}</Label>
              <select
                v-model="seriesType"
                class="flex h-10 w-full rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-xs"
              >
                <option
                  v-for="opt in SERIES_TYPE_OPTIONS"
                  :key="opt.value"
                  :value="opt.value"
                >
                  {{ translateSeriesType(opt.value, opt.label) }}
                </option>
              </select>
            </div>
            <div class="flex items-end pb-1">
              <label class="flex min-h-10 sm:min-h-0 cursor-pointer items-center gap-2 text-xs">
                <input v-model="useSeasonFolders" type="checkbox" class="accent-primary" />
                {{ t('addMedia.useSeasonFolders') }}
              </label>
            </div>
          </template>

          <div class="space-y-1" :class="isMovie ? '' : 'sm:col-span-2'">
            <Label class="text-xs text-muted-foreground">{{ t('addMedia.tagsLabel') }}</Label>
            <Input
              v-model="tagsInput"
              class="h-10 text-base sm:h-8 sm:text-xs"
              :placeholder="t('addMedia.tagsPlaceholder')"
            />
          </div>
        </div>

        <label
          v-if="canSearchOnAdd"
          class="flex min-h-10 sm:min-h-0 items-center gap-2 text-xs"
          :class="hasMonitoredTarget ? 'cursor-pointer' : 'cursor-not-allowed opacity-60'"
        >
          <input
            v-model="searchOnAdd"
            type="checkbox"
            class="accent-primary"
            :disabled="!hasMonitoredTarget"
          />
          <span>
            {{ t('addMedia.searchOnAdd') }}
            <span v-if="!hasMonitoredTarget" class="text-muted-foreground">{{ t('addMedia.searchOnAddRequiresMonitored') }}</span>
          </span>
        </label>

        <div
          v-if="addError"
          class="rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive"
        >
          {{ addError }}
        </div>
      </CardContent>

      <!-- Pinned Footer -->
      <div class="flex shrink-0 items-center justify-end gap-2 border-t bg-card p-4 sm:px-6">
        <Button variant="ghost" size="sm" class="h-10 sm:h-8" :disabled="adding" @click="requestClose">{{ t('common.cancel') }}</Button>
        <Button
          size="sm"
          class="h-10 sm:h-8"
          :disabled="adding || targets.length === 0"
          @click="confirmAdd"
        >
          <LoaderCircle v-if="adding" class="size-3.5 animate-spin" />
          {{ adding ? t('addMedia.adding') : t('addMedia.addToLibrary') }}
        </Button>
      </div>
    </Card>
  </div>
</template>

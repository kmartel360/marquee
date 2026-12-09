<script setup lang="ts">
import {
  Check,
  Clock,
  Eye,
  EyeOff,
  Film,
  Layers,
  LoaderCircle,
  Plus,
  RefreshCw,
  SlidersHorizontal,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { RouterLink } from 'vue-router'
import AddMediaModal, { type AddMediaCandidate } from '@/components/AddMediaModal.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { apiFetch } from '@/lib/api'
import { posterThumbUrl } from '@/lib/format'
import type { SearchLibraryItem } from '@/lib/search'

interface CollectionPart {
  tmdb_id: number
  title: string
  year: number | null
  overview: string | null
  poster_url: string | null
  release_date: string | null
  in_library: boolean
  media_item_id: string | null
  has_file: boolean
  monitored: boolean
  excluded: boolean
}

interface CollectionItem {
  id: string
  tmdb_id: number
  title: string
  overview: string | null
  poster_url: string | null
  backdrop_url: string | null
  monitored: boolean
  library_id: string | null
  root_folder_id: string | null
  quality_profile_id: string | null
  minimum_availability: string
  search_on_add: boolean
  last_synced_at: string | null
  total_parts: number
  in_library_count: number
  owned_count: number
  missing_count: number
  parts: CollectionPart[]
}

interface LibraryOption {
  id: string
  name: string
  media_type: string
}

interface QualityProfileOption {
  id: string
  name: string
  media_type: string
}

const collections = ref<CollectionItem[]>([])
const movieLibraries = ref<LibraryOption[]>([])
const movieProfiles = ref<QualityProfileOption[]>([])
const loading = ref(true)
const syncingAll = ref(false)
const busyCollectionId = ref<string | null>(null)
const addingMovieKey = ref<string | null>(null)
const openSettingsIds = ref<Set<string>>(new Set())
const filterMode = ref<'all' | 'monitored' | 'missing'>('all')
const searchText = ref('')
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

const addModalTarget = ref<AddMediaCandidate | null>(null)
const addModalCollection = ref<CollectionItem | null>(null)

interface PaginatedCollectionsResponse {
  items: CollectionItem[]
  total_count: number
  filtered_count: number
  monitored_count: number
  total_missing_movies: number
  page: number
  page_size: number
  has_more: boolean
}

const COLLECTIONS_PAGE_SIZE = 24
const currentPage = ref(1)
const totalCollectionsCount = ref(0)
const filteredCollectionsCount = ref(0)
const monitoredCollectionsCount = ref(0)
const serverMissingMoviesCount = ref<number | null>(null)
const hasMoreServer = ref(false)
const loadingMore = ref(false)
const isServerPaginated = ref(false)
const loadMoreSentinel = ref<HTMLElement | null>(null)
let sentinelObserver: IntersectionObserver | null = null
let searchDebounceTimer: ReturnType<typeof setTimeout> | null = null
let loadSeq = 0

const filteredCollections = computed(() => {
  if (isServerPaginated.value) return collections.value
  const q = searchText.value.trim().toLowerCase()
  return collections.value.filter((col) => {
    if (filterMode.value === 'monitored' && !col.monitored) return false
    if (filterMode.value === 'missing' && col.missing_count === 0) return false
    if (q) {
      const titleHit = col.title.toLowerCase().includes(q)
      const partHit = col.parts.some((p) => p.title.toLowerCase().includes(q))
      if (!titleHit && !partHit) return false
    }
    return true
  })
})

const visibleCollections = computed(() => filteredCollections.value)
const hasMoreCollections = computed(() =>
  isServerPaginated.value ? hasMoreServer.value : false,
)
const remainingCollectionsCount = computed(() =>
  Math.max(0, filteredCollectionsCount.value - visibleCollections.value.length),
)
const allCountDisplay = computed(() =>
  isServerPaginated.value ? totalCollectionsCount.value : collections.value.length,
)
const monitoredCountDisplay = computed(() =>
  isServerPaginated.value
    ? monitoredCollectionsCount.value
    : collections.value.filter((c) => c.monitored).length,
)
const totalMissingMovies = computed(() =>
  serverMissingMoviesCount.value !== null
    ? serverMissingMoviesCount.value
    : collections.value.reduce((acc, c) => acc + c.missing_count, 0),
)

async function loadCollectionsPage(pageNum: number, append: boolean) {
  const seq = ++loadSeq
  if (append) {
    loadingMore.value = true
  } else {
    loading.value = true
  }
  error.value = null
  try {
    const params = new URLSearchParams({
      page: String(pageNum),
      page_size: String(COLLECTIONS_PAGE_SIZE),
      filter: filterMode.value,
    })
    const q = searchText.value.trim()
    if (q) params.set('q', q)
    const res = await apiFetch<CollectionItem[] | PaginatedCollectionsResponse>(
      `/api/v1/collections?${params.toString()}`,
    )
    if (seq !== loadSeq) return
    if (Array.isArray(res)) {
      isServerPaginated.value = false
      collections.value = res
      totalCollectionsCount.value = res.length
      filteredCollectionsCount.value = res.length
      monitoredCollectionsCount.value = res.filter((c) => c.monitored).length
      serverMissingMoviesCount.value = null
      hasMoreServer.value = false
    } else {
      isServerPaginated.value = true
      collections.value = append ? [...collections.value, ...res.items] : res.items
      currentPage.value = res.page
      totalCollectionsCount.value = res.total_count
      filteredCollectionsCount.value = res.filtered_count
      monitoredCollectionsCount.value = res.monitored_count
      serverMissingMoviesCount.value = res.total_missing_movies
      hasMoreServer.value = res.has_more
    }
  } catch (err) {
    if (seq !== loadSeq) return
    error.value = err instanceof Error ? err.message : 'Failed to load collections'
  } finally {
    if (seq === loadSeq) {
      loading.value = false
      loadingMore.value = false
    }
  }
}

function showMoreCollections() {
  if (!hasMoreCollections.value || loadingMore.value) return
  void loadCollectionsPage(currentPage.value + 1, true)
}

watch(filterMode, () => {
  if (isServerPaginated.value) {
    void loadCollectionsPage(1, false)
  }
})

watch(searchText, () => {
  if (!isServerPaginated.value) return
  if (searchDebounceTimer) clearTimeout(searchDebounceTimer)
  searchDebounceTimer = setTimeout(() => {
    void loadCollectionsPage(1, false)
  }, 200)
})

watch(loadMoreSentinel, (el) => {
  if (sentinelObserver) {
    sentinelObserver.disconnect()
    sentinelObserver = null
  }
  if (!el || typeof IntersectionObserver === 'undefined') return
  sentinelObserver = new IntersectionObserver(
    (entries) => {
      if (entries.some((e) => e.isIntersecting) && hasMoreCollections.value) {
        showMoreCollections()
      }
    },
    { rootMargin: '400px 0px' },
  )
  sentinelObserver.observe(el)
})

onBeforeUnmount(() => {
  if (sentinelObserver) {
    sentinelObserver.disconnect()
    sentinelObserver = null
  }
  if (searchDebounceTimer) {
    clearTimeout(searchDebounceTimer)
    searchDebounceTimer = null
  }
})

let optionsLoaded = false

async function load() {
  if (!optionsLoaded) {
    optionsLoaded = true
    void Promise.all([
      apiFetch<LibraryOption[]>('/api/v1/libraries').catch(() => []),
      apiFetch<QualityProfileOption[]>('/api/v1/quality/profiles').catch(() => []),
    ]).then(([libs, profs]) => {
      movieLibraries.value = (Array.isArray(libs) ? libs : []).filter(
        (l) => l.media_type === 'movies',
      )
      movieProfiles.value = (Array.isArray(profs) ? profs : []).filter(
        (p) => p.media_type === 'movies' || p.media_type === 'any',
      )
    })
  }
  await loadCollectionsPage(1, false)
}

onMounted(load)

function toggleSettings(id: string) {
  const next = new Set(openSettingsIds.value)
  if (next.has(id)) next.delete(id)
  else next.add(id)
  openSettingsIds.value = next
}

function progressPct(col: CollectionItem): number {
  if (col.total_parts === 0) return 0
  return Math.round((col.owned_count / col.total_parts) * 100)
}

function openAddModal(col: CollectionItem, part: CollectionPart) {
  addModalCollection.value = col
  addModalTarget.value = {
    tmdb_id: part.tmdb_id,
    media_type: 'movies',
    title: part.title,
    year: part.year,
    poster_url: part.poster_url,
    overview: part.overview,
  }
}

function closeAddModal() {
  addModalTarget.value = null
  addModalCollection.value = null
}

async function onModalAdded(item: SearchLibraryItem) {
  closeAddModal()
  await load()
  notice.value = `Added "${item.title}" to your movie library.`
}

async function syncAll() {
  syncingAll.value = true
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{
      discovered: number
      synced: number
      added_movies: number
      errors: string[]
    }>('/api/v1/collections/sync', {
      method: 'POST',
      body: JSON.stringify({ include_unmonitored: true }),
    })
    await load()
    notice.value = `Synced ${res.synced} collection(s) (${res.discovered} newly discovered, ${res.added_movies} movie(s) added).`
    if (res.errors.length > 0) {
      error.value = res.errors.join(' · ')
    }
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Collection sync failed'
  } finally {
    syncingAll.value = false
  }
}

async function syncOne(col: CollectionItem) {
  busyCollectionId.value = col.id
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{
      title: string
      parts_count: number
      added_movies: { title: string }[]
    }>(`/api/v1/collections/${col.id}/sync`, { method: 'POST' })
    await load()
    notice.value = `Synced "${res.title}" (${res.parts_count} movies, ${res.added_movies.length} added).`
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed to sync collection'
  } finally {
    busyCollectionId.value = null
  }
}

async function updateCollectionField(
  col: CollectionItem,
  patch: Partial<{
    monitored: boolean
    library_id: string
    quality_profile_id: string
    minimum_availability: string
    search_on_add: boolean
  }>,
) {
  busyCollectionId.value = col.id
  error.value = null
  try {
    const updated = await apiFetch<CollectionItem>(`/api/v1/collections/${col.id}`, {
      method: 'PUT',
      body: JSON.stringify(patch),
    })
    collections.value = collections.value.map((c) => (c.id === updated.id ? updated : c))
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed to update collection'
  } finally {
    busyCollectionId.value = null
  }
}

async function addMissing(col: CollectionItem) {
  addingMovieKey.value = `${col.id}:all`
  error.value = null
  notice.value = null
  try {
    const added = await apiFetch<{ tmdb_id: number; title: string }[]>(
      `/api/v1/collections/${col.id}/add-missing`,
      {
        method: 'POST',
        body: JSON.stringify({ search_on_add: col.search_on_add }),
      },
    )
    await load()
    const suffix = col.search_on_add ? ' and started background search.' : '.'
    notice.value =
      added.length === 1
        ? `Added "${added[0].title}" to your movie library${suffix}`
        : `Added ${added.length} missing movie(s) from "${col.title}"${suffix}`
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed to add missing movies'
  } finally {
    addingMovieKey.value = null
  }
}
</script>

<template>
  <div class="mx-auto max-w-6xl space-y-5 p-4 sm:p-6">
    <!-- Header -->
    <div class="flex flex-col gap-3 border-b pb-4 sm:flex-row sm:items-end sm:justify-between">
      <div class="min-w-0 space-y-1">
        <h1 class="flex items-center gap-2 text-xl font-semibold tracking-tight">
          <Layers class="size-5 shrink-0 text-primary" />
          Collections
        </h1>
        <p class="text-sm text-muted-foreground">
          Track TMDB movie franchises at a glance. Click any missing poster to pick its quality profile and add it.
        </p>
      </div>
      <Button
        size="sm"
        class="h-10 sm:h-8 shrink-0 self-start sm:self-auto"
        :disabled="syncingAll || loading"
        @click="syncAll"
      >
        <LoaderCircle v-if="syncingAll" class="mr-1.5 size-4 animate-spin" />
        <RefreshCw v-else class="mr-1.5 size-4" />
        Sync Collections
      </Button>
    </div>

    <!-- Alerts -->
    <div
      v-if="error"
      role="alert"
      class="rounded-lg border border-destructive/40 bg-destructive/10 px-4 py-2.5 text-sm text-destructive wrap-anywhere"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      role="status"
      class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-400 wrap-anywhere"
    >
      {{ notice }}
    </div>

    <!-- Filters & Legend -->
    <div class="flex flex-col gap-2.5 sm:flex-row sm:items-center sm:justify-between">
      <div class="flex flex-wrap items-center gap-1.5">
        <Button
          size="sm"
          :variant="filterMode === 'all' ? 'default' : 'outline'"
          class="h-10 sm:h-8 text-xs"
          @click="filterMode = 'all'"
        >
          All ({{ allCountDisplay }})
        </Button>
        <Button
          size="sm"
          :variant="filterMode === 'monitored' ? 'default' : 'outline'"
          class="h-10 sm:h-8 text-xs"
          @click="filterMode = 'monitored'"
        >
          Monitored ({{ monitoredCountDisplay }})
        </Button>
        <Button
          size="sm"
          :variant="filterMode === 'missing' ? 'default' : 'outline'"
          class="h-10 sm:h-8 text-xs"
          @click="filterMode = 'missing'"
        >
          Missing Movies ({{ totalMissingMovies }})
        </Button>
      </div>
      <Input
        v-model="searchText"
        placeholder="Filter collections or movies…"
        class="w-full text-base sm:w-64 sm:text-sm"
      />
    </div>

    <!-- Loading / Empty -->
    <div v-if="loading" class="flex items-center justify-center py-12 text-sm text-muted-foreground">
      <LoaderCircle class="mr-2 size-4 animate-spin" />
      Loading collections…
    </div>
    <Card v-else-if="filteredCollections.length === 0">
      <CardContent class="py-10 text-center text-sm text-muted-foreground">
        <p v-if="allCountDisplay === 0">
          No movie collections discovered yet. Scan or add TMDB-matched movies, then click
          <span class="font-medium text-foreground">Sync Collections</span>.
        </p>
        <p v-else>No collections match your current filter.</p>
      </CardContent>
    </Card>

    <!-- Option A: Always-Visible Poster Strip Cards -->
    <div v-else class="space-y-4">
      <Card v-for="col in visibleCollections" :key="col.id" class="overflow-hidden">
        <CardContent class="space-y-3.5 p-4">
          <!-- Compact Collection Header -->
          <div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
            <div class="min-w-0 flex-1 space-y-1.5">
              <div class="flex flex-wrap items-center gap-2">
                <h2 class="text-base font-semibold tracking-tight text-foreground wrap-anywhere">
                  {{ col.title }}
                </h2>
                <Badge
                  v-if="col.missing_count > 0"
                  variant="outline"
                  class="border-amber-500/40 bg-amber-500/10 text-[11px] text-amber-700 dark:text-amber-400 tabular-nums"
                >
                  {{ col.missing_count }} missing
                </Badge>
                <Badge
                  v-else-if="col.total_parts > 0"
                  variant="outline"
                  class="border-emerald-500/40 bg-emerald-500/10 text-[11px] text-emerald-700 dark:text-emerald-400"
                >
                  Complete
                </Badge>
                <span class="text-xs text-muted-foreground tabular-nums">
                  {{ col.owned_count }}/{{ col.total_parts }} on disk
                  <template v-if="col.in_library_count > col.owned_count">
                    · {{ col.in_library_count - col.owned_count }} wanted
                  </template>
                </span>
              </div>

              <!-- Slim Progress Bar -->
              <div class="flex items-center gap-2.5">
                <div class="h-1.5 w-full max-w-xs overflow-hidden rounded-full bg-muted">
                  <div
                    class="h-full rounded-full bg-primary transition-all"
                    :style="{ width: `${progressPct(col)}%` }"
                  />
                </div>
                <span class="text-[11px] text-muted-foreground tabular-nums">
                  {{ progressPct(col) }}%
                </span>
              </div>
            </div>

            <!-- Action Controls -->
            <div class="flex flex-wrap items-center gap-1.5 shrink-0">
              <Button
                v-if="col.missing_count > 0"
                size="sm"
                class="h-10 sm:h-8 text-xs"
                :disabled="addingMovieKey !== null"
                @click="addMissing(col)"
              >
                <LoaderCircle
                  v-if="addingMovieKey === `${col.id}:all`"
                  class="mr-1 size-3.5 animate-spin"
                />
                <Plus v-else class="mr-1 size-3.5" />
                {{ col.search_on_add ? `Add & Search (${col.missing_count})` : `Add Missing (${col.missing_count})` }}
              </Button>
              <Button
                size="sm"
                :variant="col.monitored ? 'secondary' : 'outline'"
                class="h-10 sm:h-8 text-xs"
                :disabled="busyCollectionId === col.id"
                @click="updateCollectionField(col, { monitored: !col.monitored })"
              >
                <Eye v-if="col.monitored" class="mr-1 size-3.5" />
                <EyeOff v-else class="mr-1 size-3.5" />
                {{ col.monitored ? 'Monitored' : 'Unmonitored' }}
              </Button>
              <Button
                size="sm"
                :variant="openSettingsIds.has(col.id) ? 'secondary' : 'outline'"
                class="h-10 w-10 p-0 sm:h-8 sm:w-8"
                :aria-label="`Settings for ${col.title}`"
                :aria-expanded="openSettingsIds.has(col.id)"
                @click="toggleSettings(col.id)"
              >
                <SlidersHorizontal class="size-3.5" />
              </Button>
            </div>
          </div>

          <!-- Collapsible Collection Defaults & Sync -->
          <div
            v-if="openSettingsIds.has(col.id)"
            class="rounded-lg border bg-muted/30 p-3 space-y-3"
          >
            <p v-if="col.overview" class="text-xs text-muted-foreground">
              {{ col.overview }}
            </p>
            <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-4 items-end">
              <label class="space-y-1">
                <span class="block text-xs font-medium text-muted-foreground">Target Library</span>
                <select
                  :value="col.library_id ?? ''"
                  aria-label="Target movie library"
                  class="h-10 sm:h-8 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  :disabled="busyCollectionId === col.id"
                  @change="updateCollectionField(col, { library_id: ($event.target as HTMLSelectElement).value })"
                >
                  <option value="">Default Movie Library</option>
                  <option v-for="lib in movieLibraries" :key="lib.id" :value="lib.id">
                    {{ lib.name }}
                  </option>
                </select>
              </label>

              <label class="space-y-1">
                <span class="block text-xs font-medium text-muted-foreground">Default Quality Profile</span>
                <select
                  :value="col.quality_profile_id ?? ''"
                  aria-label="Quality profile"
                  class="h-10 sm:h-8 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  :disabled="busyCollectionId === col.id"
                  @change="updateCollectionField(col, { quality_profile_id: ($event.target as HTMLSelectElement).value })"
                >
                  <option value="">Library Default Profile</option>
                  <option v-for="prof in movieProfiles" :key="prof.id" :value="prof.id">
                    {{ prof.name }}
                  </option>
                </select>
              </label>

              <label class="space-y-1">
                <span class="block text-xs font-medium text-muted-foreground">Min. Availability</span>
                <select
                  :value="col.minimum_availability"
                  aria-label="Minimum availability"
                  class="h-10 sm:h-8 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  :disabled="busyCollectionId === col.id"
                  @change="updateCollectionField(col, { minimum_availability: ($event.target as HTMLSelectElement).value })"
                >
                  <option value="announced">Announced</option>
                  <option value="in_cinemas">In Cinemas</option>
                  <option value="released">Released</option>
                </select>
              </label>

              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8 w-full text-xs"
                :disabled="busyCollectionId === col.id"
                @click="syncOne(col)"
              >
                <LoaderCircle v-if="busyCollectionId === col.id" class="mr-1.5 size-3.5 animate-spin" />
                <RefreshCw v-else class="mr-1.5 size-3.5" />
                Sync TMDB
              </Button>
            </div>
            <div class="flex flex-wrap items-center justify-between gap-2 border-t pt-2.5">
              <label class="inline-flex min-h-10 sm:min-h-7 cursor-pointer items-center gap-2 text-xs text-foreground">
                <input
                  type="checkbox"
                  class="size-4 rounded border-input accent-primary"
                  :checked="col.search_on_add"
                  :disabled="busyCollectionId === col.id"
                  @change="updateCollectionField(col, { search_on_add: ($event.target as HTMLInputElement).checked })"
                />
                <span>Search on add (automatically search indexers when adding missing movies)</span>
              </label>
            </div>
          </div>

          <!-- Always-Visible Horizontal Poster Strip -->
          <div class="flex max-w-full gap-3 overflow-x-auto pb-1">
            <div
              v-for="part in col.parts"
              :key="part.tmdb_id"
              class="flex w-[108px] sm:w-[116px] shrink-0 flex-col gap-1.5"
            >
              <!-- Owned or Wanted (In Library) -->
              <template v-if="part.in_library && part.media_item_id">
                <RouterLink
                  :to="`/media/${part.media_item_id}`"
                  class="group block space-y-1.5 rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                >
                  <div
                    class="relative aspect-[2/3] w-full overflow-hidden rounded-lg border bg-muted shadow-sm transition-transform group-hover:scale-[1.02]"
                    :class="part.has_file ? 'border-emerald-500/40' : 'border-sky-500/40'"
                  >
                    <img
                      v-if="part.poster_url"
                      :src="posterThumbUrl(part.poster_url)"
                      :alt="part.title"
                      class="h-full w-full object-cover"
                      loading="lazy"
                      decoding="async"
                    />
                    <div
                      v-else
                      class="flex h-full w-full flex-col items-center justify-center gap-1.5 p-2 text-center text-muted-foreground"
                    >
                      <Film class="size-5 opacity-60" />
                      <span class="line-clamp-3 text-[11px] font-medium leading-tight">
                        {{ part.title }}
                      </span>
                    </div>
                    <span
                      v-if="part.has_file"
                      class="absolute top-1.5 right-1.5 inline-flex size-5 items-center justify-center rounded-full bg-emerald-600 text-white shadow-sm"
                      aria-label="On Disk"
                    >
                      <Check class="size-3" />
                    </span>
                    <span
                      v-else
                      class="absolute top-1.5 right-1.5 inline-flex size-5 items-center justify-center rounded-full bg-sky-600 text-white shadow-sm"
                      aria-label="Wanted"
                    >
                      <Clock class="size-3" />
                    </span>
                  </div>
                  <div class="min-w-0 space-y-0.5">
                    <p
                      class="truncate text-xs font-medium text-foreground group-hover:text-primary"
                      :title="part.title"
                    >
                      {{ part.title }}
                    </p>
                    <p
                      class="text-[11px] font-medium tabular-nums"
                      :class="
                        part.has_file
                          ? 'text-emerald-700 dark:text-emerald-400'
                          : 'text-sky-700 dark:text-sky-400'
                      "
                    >
                      {{ part.has_file ? 'On Disk' : 'Wanted' }}<template v-if="part.year"> · {{ part.year }}</template>
                    </p>
                  </div>
                </RouterLink>
              </template>

              <!-- Excluded -->
              <template v-else-if="part.excluded">
                <div class="space-y-1.5">
                  <div class="relative aspect-[2/3] w-full overflow-hidden rounded-lg border bg-muted opacity-55 grayscale">
                    <img
                      v-if="part.poster_url"
                      :src="posterThumbUrl(part.poster_url)"
                      :alt="part.title"
                      class="h-full w-full object-cover"
                      loading="lazy"
                      decoding="async"
                    />
                    <div
                      v-else
                      class="flex h-full w-full flex-col items-center justify-center gap-1.5 p-2 text-center text-muted-foreground"
                    >
                      <Film class="size-5 opacity-60" />
                      <span class="line-clamp-3 text-[11px] font-medium leading-tight">
                        {{ part.title }}
                      </span>
                    </div>
                    <span class="absolute top-1.5 right-1.5 rounded-full bg-background/90 px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground shadow-sm">
                      Excluded
                    </span>
                  </div>
                  <div class="min-w-0 space-y-0.5">
                    <p class="truncate text-xs font-medium text-muted-foreground" :title="part.title">
                      {{ part.title }}
                    </p>
                    <p class="text-[11px] text-muted-foreground tabular-nums">
                      Excluded<template v-if="part.year"> · {{ part.year }}</template>
                    </p>
                  </div>
                </div>
              </template>

              <!-- Missing (click poster or + Add to open AddMediaModal) -->
              <template v-else>
                <button
                  type="button"
                  :aria-label="`Add ${part.title} to library`"
                  class="group relative aspect-[2/3] w-full overflow-hidden rounded-lg border border-dashed border-amber-500/70 bg-muted text-left shadow-sm cursor-pointer transition-all hover:border-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  @click="openAddModal(col, part)"
                >
                  <img
                    v-if="part.poster_url"
                    :src="posterThumbUrl(part.poster_url)"
                    :alt="part.title"
                    class="h-full w-full object-cover opacity-75 grayscale-[55%] transition-all group-hover:opacity-100 group-hover:grayscale-0"
                    loading="lazy"
                    decoding="async"
                  />
                  <div
                    v-else
                    class="flex h-full w-full flex-col items-center justify-center gap-1.5 p-2 text-center text-muted-foreground opacity-80 transition-opacity group-hover:opacity-100"
                  >
                    <Film class="size-5 opacity-60" />
                    <span class="line-clamp-3 text-[11px] font-medium leading-tight">
                      {{ part.title }}
                    </span>
                  </div>
                  <span class="absolute top-1.5 right-1.5 rounded-full bg-amber-500 px-1.5 py-0.5 text-[10px] font-semibold text-black shadow-sm">
                    Missing
                  </span>
                </button>
                <div class="min-w-0 space-y-1">
                  <p class="truncate text-xs font-medium text-foreground" :title="part.title">
                    {{ part.title }}
                  </p>
                  <Button
                    size="sm"
                    variant="outline"
                    class="h-9 sm:h-7 w-full text-xs"
                    @click="openAddModal(col, part)"
                  >
                    <Plus class="mr-1 size-3" />
                    Add
                  </Button>
                </div>
              </template>
            </div>
          </div>
        </CardContent>
      </Card>

      <div
        v-if="hasMoreCollections"
        ref="loadMoreSentinel"
        class="flex justify-center pt-2"
      >
        <Button
          size="sm"
          variant="outline"
          class="h-10 sm:h-8 text-xs"
          :disabled="loadingMore"
          @click="showMoreCollections"
        >
          <LoaderCircle v-if="loadingMore" class="mr-1.5 size-3.5 animate-spin" />
          Show more ({{ remainingCollectionsCount }} remaining)
        </Button>
      </div>
    </div>

    <!-- Per-Movie Add Modal (lets user pick Quality Profile, Library, Root Folder, Tags, etc.) -->
    <AddMediaModal
      :target="addModalTarget"
      default-media-type="movies"
      :default-library-id="addModalCollection?.library_id ?? undefined"
      :default-quality-profile-id="addModalCollection?.quality_profile_id ?? undefined"
      :default-minimum-availability="addModalCollection?.minimum_availability ?? undefined"
      @close="closeAddModal"
      @added="onModalAdded"
    />
  </div>
</template>

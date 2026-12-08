<script setup lang="ts">
import {
  Check,
  ChevronDown,
  ChevronUp,
  Eye,
  EyeOff,
  Film,
  Layers,
  LoaderCircle,
  Plus,
  RefreshCw,
} from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { RouterLink } from 'vue-router'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { apiFetch } from '@/lib/api'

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
const expandedIds = ref<Set<string>>(new Set())
const filterMode = ref<'all' | 'monitored' | 'missing'>('all')
const searchText = ref('')
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

const filteredCollections = computed(() => {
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

const totalMissingMovies = computed(() =>
  collections.value.reduce((acc, c) => acc + c.missing_count, 0),
)

async function load() {
  loading.value = true
  error.value = null
  try {
    const [cols, libs, profs] = await Promise.all([
      apiFetch<CollectionItem[]>('/api/v1/collections'),
      apiFetch<LibraryOption[]>('/api/v1/libraries').catch(() => []),
      apiFetch<QualityProfileOption[]>('/api/v1/quality/profiles').catch(() => []),
    ])
    collections.value = Array.isArray(cols) ? cols : []
    movieLibraries.value = (Array.isArray(libs) ? libs : []).filter(
      (l) => l.media_type === 'movies',
    )
    movieProfiles.value = (Array.isArray(profs) ? profs : []).filter(
      (p) => p.media_type === 'movies' || p.media_type === 'any',
    )
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed to load collections'
  } finally {
    loading.value = false
  }
}

onMounted(load)

function toggleExpanded(id: string) {
  const next = new Set(expandedIds.value)
  if (next.has(id)) next.delete(id)
  else next.add(id)
  expandedIds.value = next
}

function progressPct(col: CollectionItem): number {
  if (col.total_parts === 0) return 0
  return Math.round((col.owned_count / col.total_parts) * 100)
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

async function addMissing(col: CollectionItem, tmdbIds?: number[]) {
  const key = tmdbIds ? `${col.id}:${tmdbIds[0]}` : `${col.id}:all`
  addingMovieKey.value = key
  error.value = null
  notice.value = null
  try {
    const added = await apiFetch<{ tmdb_id: number; title: string }[]>(
      `/api/v1/collections/${col.id}/add-missing`,
      {
        method: 'POST',
        body: JSON.stringify(tmdbIds ? { tmdb_ids: tmdbIds } : {}),
      },
    )
    await load()
    notice.value =
      added.length === 1
        ? `Added "${added[0].title}" to your movie library.`
        : `Added ${added.length} missing movie(s) from "${col.title}".`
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
    <div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
      <div class="min-w-0 space-y-1">
        <h1 class="flex items-center gap-2 text-2xl font-bold tracking-tight">
          <Layers class="size-6 shrink-0 text-primary" />
          Collections
        </h1>
        <p class="text-sm text-muted-foreground">
          Track TMDB movie franchises discovered from your library and add missing sequels in one click.
        </p>
      </div>
      <Button
        size="sm"
        class="h-10 sm:h-9 shrink-0 self-start sm:self-auto"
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
      class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive wrap-anywhere"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      role="status"
      class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-sm text-emerald-700 dark:text-emerald-400 wrap-anywhere"
    >
      {{ notice }}
    </div>

    <!-- Filters -->
    <div class="flex flex-col gap-2.5 sm:flex-row sm:items-center sm:justify-between">
      <div class="flex flex-wrap items-center gap-1.5">
        <Button
          size="sm"
          :variant="filterMode === 'all' ? 'default' : 'outline'"
          class="h-9 sm:h-8 text-xs"
          @click="filterMode = 'all'"
        >
          All ({{ collections.length }})
        </Button>
        <Button
          size="sm"
          :variant="filterMode === 'monitored' ? 'default' : 'outline'"
          class="h-9 sm:h-8 text-xs"
          @click="filterMode = 'monitored'"
        >
          Monitored ({{ collections.filter((c) => c.monitored).length }})
        </Button>
        <Button
          size="sm"
          :variant="filterMode === 'missing' ? 'default' : 'outline'"
          class="h-9 sm:h-8 text-xs"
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
        <p v-if="collections.length === 0">
          No movie collections discovered yet. Scan or add TMDB-matched movies, then click
          <span class="font-medium text-foreground">Sync Collections</span>.
        </p>
        <p v-else>No collections match your current filter.</p>
      </CardContent>
    </Card>

    <!-- Collection Cards -->
    <div v-else class="space-y-3">
      <Card v-for="col in filteredCollections" :key="col.id" class="overflow-hidden">
        <CardContent class="space-y-3 p-4">
          <div class="flex flex-col gap-3 sm:flex-row sm:items-start">
            <img
              v-if="col.poster_url"
              :src="col.poster_url"
              :alt="col.title"
              class="h-24 w-16 shrink-0 rounded-md border object-cover"
              loading="lazy"
            />
            <div
              v-else
              class="flex h-24 w-16 shrink-0 items-center justify-center rounded-md border bg-muted text-muted-foreground"
            >
              <Film class="size-6" />
            </div>

            <div class="min-w-0 flex-1 space-y-2">
              <div class="flex flex-wrap items-center gap-2">
                <h2 class="text-base font-semibold text-foreground wrap-anywhere">
                  {{ col.title }}
                </h2>
                <Badge
                  :variant="col.monitored ? 'default' : 'secondary'"
                  class="text-[10px]"
                >
                  {{ col.monitored ? 'Monitored' : 'Unmonitored' }}
                </Badge>
                <Badge
                  v-if="col.missing_count > 0"
                  variant="outline"
                  class="border-amber-500/40 bg-amber-500/10 text-[10px] text-amber-700 dark:text-amber-400"
                >
                  {{ col.missing_count }} missing
                </Badge>
                <Badge
                  v-else-if="col.total_parts > 0"
                  variant="outline"
                  class="border-emerald-500/40 bg-emerald-500/10 text-[10px] text-emerald-700 dark:text-emerald-400"
                >
                  Complete
                </Badge>
              </div>

              <p v-if="col.overview" class="line-clamp-2 text-xs text-muted-foreground">
                {{ col.overview }}
              </p>

              <!-- Progress Bar -->
              <div class="space-y-1">
                <div class="flex items-center justify-between text-xs text-muted-foreground tabular-nums">
                  <span>{{ col.owned_count }} / {{ col.total_parts }} on disk · {{ col.in_library_count }} in library</span>
                  <span>{{ progressPct(col) }}%</span>
                </div>
                <div class="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                  <div
                    class="h-full rounded-full bg-primary transition-all"
                    :style="{ width: `${progressPct(col)}%` }"
                  />
                </div>
              </div>

              <!-- Quick Config Row -->
              <div class="grid grid-cols-1 gap-2 pt-1 sm:grid-cols-3">
                <select
                  :value="col.library_id ?? ''"
                  aria-label="Target movie library"
                  class="h-9 sm:h-8 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  :disabled="busyCollectionId === col.id"
                  @change="updateCollectionField(col, { library_id: ($event.target as HTMLSelectElement).value })"
                >
                  <option value="">Default Movie Library</option>
                  <option v-for="lib in movieLibraries" :key="lib.id" :value="lib.id">
                    {{ lib.name }}
                  </option>
                </select>
                <select
                  :value="col.quality_profile_id ?? ''"
                  aria-label="Quality profile"
                  class="h-9 sm:h-8 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  :disabled="busyCollectionId === col.id"
                  @change="updateCollectionField(col, { quality_profile_id: ($event.target as HTMLSelectElement).value })"
                >
                  <option value="">Library Default Profile</option>
                  <option v-for="prof in movieProfiles" :key="prof.id" :value="prof.id">
                    {{ prof.name }}
                  </option>
                </select>
                <select
                  :value="col.minimum_availability"
                  aria-label="Minimum availability"
                  class="h-9 sm:h-8 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  :disabled="busyCollectionId === col.id"
                  @change="updateCollectionField(col, { minimum_availability: ($event.target as HTMLSelectElement).value })"
                >
                  <option value="announced">Announced</option>
                  <option value="in_cinemas">In Cinemas</option>
                  <option value="released">Released</option>
                </select>
              </div>
            </div>

            <!-- Action Buttons -->
            <div class="flex flex-wrap items-center gap-2 sm:flex-col sm:items-end">
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8 text-xs"
                :disabled="busyCollectionId === col.id"
                @click="updateCollectionField(col, { monitored: !col.monitored })"
              >
                <EyeOff v-if="col.monitored" class="mr-1 size-3.5" />
                <Eye v-else class="mr-1 size-3.5" />
                {{ col.monitored ? 'Unmonitor' : 'Monitor' }}
              </Button>
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8 text-xs"
                :disabled="busyCollectionId === col.id"
                @click="syncOne(col)"
              >
                <LoaderCircle v-if="busyCollectionId === col.id" class="mr-1 size-3.5 animate-spin" />
                <RefreshCw v-else class="mr-1 size-3.5" />
                Sync TMDB
              </Button>
              <Button
                v-if="col.missing_count > 0"
                size="sm"
                class="h-10 sm:h-8 text-xs"
                :disabled="addingMovieKey !== null"
                @click="addMissing(col)"
              >
                <LoaderCircle v-if="addingMovieKey === `${col.id}:all`" class="mr-1 size-3.5 animate-spin" />
                <Plus v-else class="mr-1 size-3.5" />
                Add Missing ({{ col.missing_count }})
              </Button>
            </div>
          </div>

          <!-- Expandable Parts List -->
          <div class="border-t pt-2">
            <button
              type="button"
              class="flex w-full items-center justify-between py-1 text-xs font-medium text-muted-foreground hover:text-foreground"
              @click="toggleExpanded(col.id)"
            >
              <span>Movies in Collection ({{ col.parts.length }})</span>
              <ChevronUp v-if="expandedIds.has(col.id)" class="size-4" />
              <ChevronDown v-else class="size-4" />
            </button>

            <div v-if="expandedIds.has(col.id)" class="mt-2 divide-y rounded-md border">
              <div
                v-for="part in col.parts"
                :key="part.tmdb_id"
                class="flex flex-col gap-2 px-3 py-2.5 sm:flex-row sm:items-center sm:justify-between"
              >
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-center gap-2">
                    <RouterLink
                      v-if="part.media_item_id"
                      :to="`/media/${part.media_item_id}`"
                      class="font-medium text-sm text-primary hover:underline wrap-anywhere"
                    >
                      {{ part.title }}
                    </RouterLink>
                    <span v-else class="font-medium text-sm text-foreground wrap-anywhere">
                      {{ part.title }}
                    </span>
                    <span v-if="part.year" class="text-xs text-muted-foreground tabular-nums">
                      ({{ part.year }})
                    </span>
                  </div>
                </div>
                <div class="flex items-center gap-2 shrink-0">
                  <Badge
                    v-if="part.has_file"
                    variant="outline"
                    class="border-emerald-500/40 bg-emerald-500/10 text-[10px] text-emerald-700 dark:text-emerald-400"
                  >
                    <Check class="mr-1 size-3" />
                    On Disk
                  </Badge>
                  <Badge v-else-if="part.in_library" variant="secondary" class="text-[10px]">
                    In Library
                  </Badge>
                  <Badge v-else-if="part.excluded" variant="outline" class="text-[10px] text-muted-foreground">
                    Excluded
                  </Badge>
                  <Button
                    v-else
                    size="sm"
                    variant="outline"
                    class="h-9 sm:h-7 text-xs"
                    :disabled="addingMovieKey !== null"
                    @click="addMissing(col, [part.tmdb_id])"
                  >
                    <LoaderCircle
                      v-if="addingMovieKey === `${col.id}:${part.tmdb_id}`"
                      class="mr-1 size-3 animate-spin"
                    />
                    <Plus v-else class="mr-1 size-3" />
                    Add
                  </Button>
                </div>
              </div>
            </div>
          </div>
        </CardContent>
      </Card>
    </div>
  </div>
</template>

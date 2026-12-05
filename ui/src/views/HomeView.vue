<script setup lang="ts">
import { Film, FolderPlus, Plus, RefreshCw, Search, X } from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import AppShell from '@/components/AppShell.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { ApiError, apiFetch, getBasePath } from '@/lib/api'

interface MediaFile {
  id: string
  resolution: string | null
  hdr_format: string | null
}

interface VersionTarget {
  id: string
  library_id: string
  label: string
  files: MediaFile[]
}

interface MediaItem {
  id: string
  media_type: string
  title: string
  year: number | null
  poster_url: string | null
  versions: VersionTarget[]
}

interface LibraryOption {
  id: string
  name: string
  media_type: string
  default_tier: string
}

interface TmdbResult {
  tmdb_id: number
  title: string
  year: number | null
  overview: string | null
  poster_url: string | null
}

const route = useRoute()
const items = ref<MediaItem[]>([])
const libraries = ref<LibraryOption[]>([])
const search = ref('')
const loading = ref(false)
const scanning = ref(false)
const scanProgress = ref<{ library_name: string; processed: number; total: number; current_title: string } | null>(null)
const error = ref<string | null>(null)

// Add Title drawer state
const showAddPanel = ref(false)
const addType = ref<'movies' | 'tv' | 'anime'>('movies')
const addQuery = ref('')
const addResults = ref<TmdbResult[]>([])
const selectedLibIds = ref<string[]>([])
const searchingTmdb = ref(false)
const addingId = ref<number | null>(null)

let eventSource: EventSource | null = null

const activeLibraryId = computed(() =>
  typeof route.params.libraryId === 'string' ? route.params.libraryId : '',
)

const matchingLibraries = computed(() =>
  libraries.value.filter((l) => l.media_type === addType.value),
)

async function loadItems() {
  loading.value = true
  error.value = null
  try {
    const params = new URLSearchParams()
    if (activeLibraryId.value) params.set('library_id', activeLibraryId.value)
    if (search.value.trim()) params.set('q', search.value.trim())
    const qs = params.toString()
    items.value = await apiFetch<MediaItem[]>(`/api/v1/library/items${qs ? `?${qs}` : ''}`)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load library'
  } finally {
    loading.value = false
  }
}

async function loadLibraries() {
  try {
    libraries.value = await apiFetch<LibraryOption[]>('/api/v1/libraries')
  } catch {
    // ignore
  }
}

function connectEvents() {
  eventSource?.close()
  eventSource = new EventSource(`${getBasePath()}/api/v1/events`)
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
      // ignore malformed event
    }
  })
  eventSource.addEventListener('scan_completed', async () => {
    scanning.value = false
    scanProgress.value = null
    await loadItems()
  })
  eventSource.addEventListener('scan_failed', (ev) => {
    scanning.value = false
    scanProgress.value = null
    try {
      const payload = JSON.parse((ev as MessageEvent).data)
      error.value = `Scan failed: ${payload.error}`
    } catch {
      error.value = 'Background library scan failed'
    }
  })
}

async function scanNow() {
  scanning.value = true
  error.value = null
  try {
    const base = activeLibraryId.value
      ? `/api/v1/libraries/${activeLibraryId.value}/scan`
      : '/api/v1/libraries/scan-all'
    await apiFetch(`${base}?background=true`, { method: 'POST' })
  } catch (err) {
    scanning.value = false
    error.value = err instanceof ApiError ? err.displayMessage() : 'Library scan failed'
  }
}

async function searchTmdb() {
  if (!addQuery.value.trim()) return
  searchingTmdb.value = true
  error.value = null
  try {
    addResults.value = await apiFetch<TmdbResult[]>(
      `/api/v1/library/tmdb/search?media_type=${addType.value}&q=${encodeURIComponent(addQuery.value.trim())}`,
    )
    if (selectedLibIds.value.length === 0 && matchingLibraries.value.length > 0) {
      selectedLibIds.value = [matchingLibraries.value[0].id]
    }
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'TMDB search failed'
  } finally {
    searchingTmdb.value = false
  }
}

function toggleLib(id: string) {
  if (selectedLibIds.value.includes(id)) {
    selectedLibIds.value = selectedLibIds.value.filter((x) => x !== id)
  } else {
    selectedLibIds.value = [...selectedLibIds.value, id]
  }
}

async function addTitle(tmdbId: number) {
  addingId.value = tmdbId
  error.value = null
  try {
    await apiFetch('/api/v1/library/items', {
      method: 'POST',
      body: JSON.stringify({
        media_type: addType.value,
        tmdb_id: tmdbId,
        library_ids: selectedLibIds.value,
      }),
    })
    showAddPanel.value = false
    addResults.value = []
    addQuery.value = ''
    await loadItems()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add title'
  } finally {
    addingId.value = null
  }
}

onMounted(() => {
  loadItems()
  loadLibraries()
  connectEvents()
})

onBeforeUnmount(() => {
  eventSource?.close()
})

watch(activeLibraryId, loadItems)
</script>

<template>
  <AppShell :title="activeLibraryId ? 'Library' : 'All Media'">
    <div class="mx-auto max-w-6xl space-y-6">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="relative w-full max-w-sm">
          <Search class="pointer-events-none absolute left-3 top-2.5 size-4 text-muted-foreground" />
          <Input
            v-model="search"
            placeholder="Filter titles…"
            class="pl-9"
            @keyup.enter="loadItems"
          />
        </div>
        <div class="flex flex-wrap gap-2">
          <Button size="sm" @click="showAddPanel = !showAddPanel">
            <Plus class="size-3.5" />
            Add Title
          </Button>
          <Button size="sm" variant="outline" :disabled="scanning" @click="scanNow">
            <RefreshCw class="size-3.5" :class="{ 'animate-spin': scanning }" />
            {{ scanning ? 'Scanning…' : 'Scan Library' }}
          </Button>
          <RouterLink to="/settings/libraries">
            <Button size="sm" variant="secondary">
              <FolderPlus class="size-3.5" />
              Manage Libraries
            </Button>
          </RouterLink>
        </div>
      </div>

      <!-- Live SSE Scan Progress Banner -->
      <div
        v-if="scanning"
        class="rounded-lg border bg-card p-3 text-xs space-y-2"
      >
        <div class="flex items-center justify-between">
          <span class="font-medium">
            Scanning {{ scanProgress?.library_name ?? 'Libraries' }}…
            <span v-if="scanProgress?.current_title" class="text-muted-foreground">
              — {{ scanProgress.current_title }}
            </span>
          </span>
          <span v-if="scanProgress && scanProgress.total > 0" class="font-mono text-muted-foreground">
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

      <!-- Add Title from TMDB Panel -->
      <Card v-if="showAddPanel">
        <CardHeader class="flex-row items-center justify-between">
          <div>
            <CardTitle class="text-base">Add New Title (TMDB)</CardTitle>
            <CardDescription>
              Search TMDB and attach one or more Libraries / Version Targets (e.g. 1080p + 4K).
            </CardDescription>
          </div>
          <Button size="icon" variant="ghost" @click="showAddPanel = false">
            <X class="size-4" />
          </Button>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="flex flex-wrap gap-2">
            <select
              v-model="addType"
              class="h-9 rounded-md border border-input bg-background px-3 text-sm"
              @change="selectedLibIds = []"
            >
              <option value="movies">Movies</option>
              <option value="tv">TV Shows</option>
              <option value="anime">Anime</option>
            </select>
            <Input
              v-model="addQuery"
              placeholder="Search TMDB title…"
              class="max-w-md"
              @keyup.enter="searchTmdb"
            />
            <Button size="sm" :disabled="searchingTmdb" @click="searchTmdb">
              {{ searchingTmdb ? 'Searching…' : 'Search' }}
            </Button>
          </div>

          <div v-if="matchingLibraries.length > 0" class="flex flex-wrap items-center gap-2 text-xs">
            <span class="text-muted-foreground">Target Libraries:</span>
            <button
              v-for="lib in matchingLibraries"
              :key="lib.id"
              type="button"
              class="rounded-md border px-2.5 py-1 transition-colors cursor-pointer"
              :class="
                selectedLibIds.includes(lib.id)
                  ? 'border-primary bg-primary text-primary-foreground'
                  : 'bg-background text-muted-foreground hover:text-foreground'
              "
              @click="toggleLib(lib.id)"
            >
              {{ lib.name }} ({{ lib.default_tier }})
            </button>
          </div>

          <div v-if="addResults.length > 0" class="grid gap-3 sm:grid-cols-2">
            <div
              v-for="r in addResults.slice(0, 8)"
              :key="r.tmdb_id"
              class="flex gap-3 rounded-lg border bg-background/60 p-2.5"
            >
              <img
                v-if="r.poster_url"
                :src="r.poster_url"
                :alt="r.title"
                class="h-20 w-14 shrink-0 rounded object-cover"
              />
              <div class="min-w-0 flex-1 space-y-1">
                <div class="flex items-center justify-between gap-2">
                  <p class="truncate text-sm font-medium">
                    {{ r.title }} <span v-if="r.year" class="text-muted-foreground">({{ r.year }})</span>
                  </p>
                  <Button
                    size="sm"
                    variant="outline"
                    :disabled="addingId === r.tmdb_id"
                    @click="addTitle(r.tmdb_id)"
                  >
                    {{ addingId === r.tmdb_id ? 'Adding…' : 'Add' }}
                  </Button>
                </div>
                <p class="line-clamp-2 text-xs text-muted-foreground">{{ r.overview }}</p>
              </div>
            </div>
          </div>
        </CardContent>
      </Card>

      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
      >
        {{ error }}
      </div>

      <div
        v-if="!loading && items.length === 0"
        class="flex min-h-[50vh] flex-col items-center justify-center rounded-xl border border-dashed p-10 text-center"
      >
        <Film class="size-10 text-muted-foreground/60" />
        <h2 class="mt-3 text-base font-medium">No media items indexed yet</h2>
        <p class="mt-1 max-w-sm text-sm text-muted-foreground">
          Add your Movies, TV, or Anime root folders in Settings → Libraries and run a read-only scan, or click Add Title above.
        </p>
        <RouterLink to="/settings/libraries" class="mt-4">
          <Button size="sm">Configure Libraries</Button>
        </RouterLink>
      </div>

      <div v-else class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5">
        <RouterLink
          v-for="item in items"
          :key="item.id"
          :to="`/media/${item.id}`"
          class="group overflow-hidden rounded-xl border bg-card transition-colors hover:border-primary/50"
        >
          <div class="relative aspect-[2/3] w-full bg-muted">
            <img
              v-if="item.poster_url"
              :src="item.poster_url"
              :alt="item.title"
              class="h-full w-full object-cover transition-transform duration-300 group-hover:scale-105"
              loading="lazy"
            />
            <div v-else class="flex h-full items-center justify-center p-4 text-center text-xs text-muted-foreground">
              {{ item.title }}
            </div>
            <div class="absolute right-2 top-2 flex flex-col items-end gap-1">
              <Badge
                v-for="v in item.versions"
                :key="v.id"
                variant="secondary"
                class="bg-background/85 text-[10px] backdrop-blur-xs"
              >
                {{ v.label }}
              </Badge>
            </div>
          </div>
          <div class="p-3">
            <p class="truncate text-sm font-medium">{{ item.title }}</p>
            <div class="mt-1 flex items-center justify-between text-xs text-muted-foreground">
              <span>{{ item.year || '—' }}</span>
              <span class="uppercase">{{ item.media_type }}</span>
            </div>
          </div>
        </RouterLink>
      </div>
    </div>
  </AppShell>
</template>

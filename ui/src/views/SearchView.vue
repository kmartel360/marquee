<script setup lang="ts">
import {
  Check,
  Film,
  LoaderCircle,
  Plus,
  Search,
  Sparkles,
  Star,
  Tv,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import AddMediaModal, { type AddMediaCandidate } from '@/components/AddMediaModal.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { ApiError, apiFetch } from '@/lib/api'
import {
  type DiscoverSearchItem,
  mediaTypeLabel,
  type SearchLibraryItem,
  type SearchLibraryOption,
  unifiedSearch,
} from '@/lib/search'
import { useAuthStore } from '@/stores/auth'
import { useShellStore } from '@/stores/shell'

type FilterTab = 'all' | 'library' | 'movies' | 'tv'

const route = useRoute()
const router = useRouter()
const auth = useAuthStore()
const shell = useShellStore()

const loading = ref(false)
const error = ref<string | null>(null)
const tmdbConfigured = ref(true)
const tmdbError = ref<string | null>(null)
const libraryResults = ref<SearchLibraryItem[]>([])
const discoverResults = ref<DiscoverSearchItem[]>([])
const libraries = ref<SearchLibraryOption[]>([])

const activeTab = ref<FilterTab>('all')

// Quick-add modal state
const addTarget = ref<AddMediaCandidate | null>(null)

const searchQuery = computed(() =>
  typeof route.query.q === 'string' ? route.query.q.trim() : '',
)

const canManageLibrary = computed(
  () => auth.user?.permissions.includes('library.manage') ?? false,
)

const filteredLibrary = computed(() => {
  if (activeTab.value === 'movies') {
    return libraryResults.value.filter((i) => i.media_type === 'movies')
  }
  if (activeTab.value === 'tv') {
    return libraryResults.value.filter((i) => i.media_type === 'tv' || i.media_type === 'anime')
  }
  return libraryResults.value
})

const filteredDiscover = computed(() => {
  if (activeTab.value === 'library') return []
  if (activeTab.value === 'movies') {
    return discoverResults.value.filter((i) => i.media_type === 'movies')
  }
  if (activeTab.value === 'tv') {
    return discoverResults.value.filter((i) => i.media_type !== 'movies')
  }
  return discoverResults.value
})

const hasAnyVisibleResults = computed(
  () => filteredLibrary.value.length > 0 || filteredDiscover.value.length > 0,
)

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

async function loadLibraries() {
  try {
    libraries.value = await apiFetch<SearchLibraryOption[]>('/api/v1/libraries')
  } catch {
    // ignore if user lacks permission
  }
}

function openAddModal(item: DiscoverSearchItem) {
  addTarget.value = item
}

function closeAddModal() {
  addTarget.value = null
}

function onMediaAdded(created: SearchLibraryItem) {
  const matchedTmdbId = created.tmdb_id ?? addTarget.value?.tmdb_id ?? null
  if (matchedTmdbId !== null) {
    const targetType =
      created.media_type === 'anime' ? 'tv' : (created.media_type || addTarget.value?.media_type)
    discoverResults.value = discoverResults.value.map((d) =>
      d.tmdb_id === matchedTmdbId && (!targetType || d.media_type === targetType)
        ? { ...d, library_item_id: created.id }
        : d,
    )
  }

  if (!libraryResults.value.some((i) => i.id === created.id)) {
    libraryResults.value = [created, ...libraryResults.value]
  }

  closeAddModal()
}

let searchAbortController: AbortController | null = null
let searchSeq = 0

async function runSearch() {
  searchAbortController?.abort()
  const reqId = ++searchSeq
  const q = searchQuery.value
  if (!q) {
    libraryResults.value = []
    discoverResults.value = []
    error.value = null
    tmdbError.value = null
    loading.value = false
    return
  }

  const controller = new AbortController()
  searchAbortController = controller
  loading.value = true
  error.value = null
  tmdbError.value = null

  try {
    const res = await unifiedSearch(q, { limit: 24, signal: controller.signal })
    if (controller.signal.aborted || reqId !== searchSeq) return
    libraryResults.value = res.library
    discoverResults.value = res.discover
    tmdbConfigured.value = res.tmdb_configured
    tmdbError.value = res.tmdb_error

    // If navigated with ?add=movies:123 from the topbar dropdown, open the add modal.
    if (typeof route.query.add === 'string') {
      if (canManageLibrary.value) {
        const [mt, idStr] = route.query.add.split(':')
        const tmdbId = Number(idStr)
        const match = res.discover.find(
          (d) => d.media_type === mt && d.tmdb_id === tmdbId && !d.library_item_id,
        )
        if (match) {
          openAddModal(match)
        }
      }
      // Always clean ?add from URL so refresh doesn't re-open
      router.replace({ name: 'search', query: { q } })
    }
  } catch (err) {
    if (controller.signal.aborted || (err instanceof DOMException && err.name === 'AbortError')) {
      return
    }
    if (reqId !== searchSeq) return
    error.value = err instanceof ApiError ? err.displayMessage() : 'Search failed'
  } finally {
    if (!controller.signal.aborted && reqId === searchSeq) {
      loading.value = false
    }
  }
}

onBeforeUnmount(() => {
  searchAbortController?.abort()
})

onMounted(async () => {
  await loadLibraries()
  await runSearch()
})

watch(
  searchQuery,
  (q) => {
    shell.setTitle(q ? `Search: ${q}` : 'Search')
  },
  { immediate: true },
)
watch(searchQuery, runSearch)
watch(
  () => route.query.add,
  (addParam) => {
    if (typeof addParam !== 'string' || !canManageLibrary.value) return
    const [mt, idStr] = addParam.split(':')
    const tmdbId = Number(idStr)
    const match = discoverResults.value.find(
      (d) => d.media_type === mt && d.tmdb_id === tmdbId && !d.library_item_id,
    )
    if (match) {
      openAddModal(match)
      router.replace({ name: 'search', query: { q: searchQuery.value } })
    }
  },
)
</script>

<template>
  <div class="mx-auto max-w-6xl space-y-6">
      <!-- Header & Filter Tabs -->
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 class="text-xl font-semibold tracking-tight">
            <template v-if="searchQuery">
              Results for “{{ searchQuery }}”
            </template>
            <template v-else>
              Search Movies &amp; TV Shows
            </template>
          </h1>
          <p v-if="searchQuery && !loading" class="mt-0.5 text-xs text-muted-foreground">
            {{ libraryResults.length }} in library · {{ discoverResults.length }} from TMDB
          </p>
        </div>

        <div class="flex flex-wrap items-center gap-1.5">
          <button
            v-for="tab in ([
              { key: 'all', label: 'All' },
              { key: 'library', label: 'In Library' },
              { key: 'movies', label: 'Movies' },
              { key: 'tv', label: 'TV Shows' },
            ] as const)"
            :key="tab.key"
            type="button"
            class="min-h-10 sm:min-h-8 rounded-md border px-3 py-1.5 text-xs font-medium transition-colors cursor-pointer"
            :class="
              activeTab === tab.key
                ? 'border-primary bg-primary text-primary-foreground'
                : 'bg-card text-muted-foreground hover:text-foreground'
            "
            @click="activeTab = tab.key"
          >
            {{ tab.label }}
          </button>
        </div>
      </div>

      <!-- Error / TMDB Warning -->
      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
      >
        {{ error }}
      </div>

      <div
        v-if="!tmdbConfigured && searchQuery"
        class="rounded-md border bg-card p-3 text-xs text-muted-foreground"
      >
        TMDB API key is not configured — showing local library matches only.
        <RouterLink
          to="/settings/metadata"
          class="ml-1 font-medium text-foreground underline underline-offset-2"
        >
          Configure TMDB in Settings → Metadata Providers
        </RouterLink>
      </div>

      <div
        v-else-if="tmdbError"
        class="rounded-md border border-amber-500/30 bg-amber-500/10 p-3 text-xs text-amber-300"
      >
        TMDB search unavailable: {{ tmdbError }}
      </div>

      <!-- Empty query prompt -->
      <div
        v-if="!searchQuery"
        class="flex min-h-[45dvh] flex-col items-center justify-center rounded-xl border border-dashed p-10 text-center"
      >
        <Search class="size-10 text-muted-foreground/60" />
        <h2 class="mt-3 text-base font-medium">Search across Marquee</h2>
        <p class="mt-1 max-w-sm text-sm text-muted-foreground">
          Use the search bar at the top of the app (or press <kbd class="rounded border bg-muted px-1.5 py-0.5 font-mono text-xs">Ctrl K</kbd>) to find movies, TV shows, and anime.
        </p>
      </div>

      <!-- Loading -->
      <div
        v-else-if="loading"
        class="flex min-h-[40dvh] items-center justify-center gap-2 text-sm text-muted-foreground"
      >
        <LoaderCircle class="size-4 animate-spin" />
        Searching…
      </div>

      <!-- No results -->
      <div
        v-else-if="!hasAnyVisibleResults"
        class="flex min-h-[40dvh] flex-col items-center justify-center rounded-xl border border-dashed p-10 text-center"
      >
        <Film class="size-10 text-muted-foreground/60" />
        <h2 class="mt-3 text-base font-medium">No matches found</h2>
        <p class="mt-1 max-w-sm text-sm text-muted-foreground">
          Try a different title, year, or filter tab.
        </p>
      </div>

      <template v-else>
        <!-- Library Section -->
        <section v-if="filteredLibrary.length > 0" class="space-y-3">
          <h2 class="text-sm font-semibold uppercase tracking-wider text-muted-foreground">
            In Your Library ({{ filteredLibrary.length }})
          </h2>
          <div class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5">
            <RouterLink
              v-for="item in filteredLibrary"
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
                <div
                  v-else
                  class="flex h-full flex-col items-center justify-center gap-2 p-4 text-center text-xs text-muted-foreground"
                >
                  <component :is="iconForMediaType(item.media_type)" class="size-8 opacity-50" />
                  <span>{{ item.title }}</span>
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
        </section>

        <!-- Discover (TMDB) Section -->
        <section v-if="filteredDiscover.length > 0" class="space-y-3">
          <h2 class="text-sm font-semibold uppercase tracking-wider text-muted-foreground">
            Movies &amp; TV Shows ({{ filteredDiscover.length }})
          </h2>
          <div class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5">
            <div
              v-for="item in filteredDiscover"
              :key="`${item.media_type}-${item.tmdb_id}`"
              class="flex flex-col overflow-hidden rounded-xl border bg-card"
            >
              <div class="relative aspect-[2/3] w-full bg-muted">
                <img
                  v-if="item.poster_url"
                  :src="item.poster_url"
                  :alt="item.title"
                  class="h-full w-full object-cover"
                  loading="lazy"
                />
                <div
                  v-else
                  class="flex h-full flex-col items-center justify-center gap-2 p-4 text-center text-xs text-muted-foreground"
                >
                  <component :is="iconForMediaType(item.media_type)" class="size-8 opacity-50" />
                  <span>{{ item.title }}</span>
                </div>

                <div class="absolute left-2 top-2">
                  <Badge
                    variant="secondary"
                    class="bg-background/85 text-[10px] uppercase backdrop-blur-xs"
                  >
                    {{ mediaTypeLabel(item.media_type) }}
                  </Badge>
                </div>

                <div
                  v-if="item.vote_average"
                  class="absolute right-2 top-2 inline-flex items-center gap-1 rounded-md bg-background/85 px-1.5 py-0.5 text-[11px] font-medium backdrop-blur-xs"
                >
                  <Star class="size-3 fill-amber-400 text-amber-400" />
                  {{ item.vote_average.toFixed(1) }}
                </div>
              </div>

              <div class="flex flex-1 flex-col justify-between gap-2.5 p-3">
                <div>
                  <p class="truncate text-sm font-medium" :title="item.title">{{ item.title }}</p>
                  <p class="mt-0.5 text-xs text-muted-foreground">{{ item.year || '—' }}</p>
                  <p
                    v-if="item.overview"
                    class="mt-1.5 line-clamp-2 text-[11px] text-muted-foreground"
                  >
                    {{ item.overview }}
                  </p>
                </div>

                <div>
                  <RouterLink
                    v-if="item.library_item_id"
                    :to="`/media/${item.library_item_id}`"
                    class="block"
                  >
                    <Button size="sm" variant="secondary" class="w-full">
                      <Check class="size-3.5 text-emerald-400" />
                      In Library
                    </Button>
                  </RouterLink>
                  <Button
                    v-else-if="canManageLibrary"
                    size="sm"
                    variant="outline"
                    class="w-full"
                    @click="openAddModal(item)"
                  >
                    <Plus class="size-3.5" />
                    Add to Library
                  </Button>
                </div>
              </div>
            </div>
          </div>
        </section>
      </template>
    </div>

    <!-- Unified Add to Library Modal -->
    <AddMediaModal
      :target="addTarget"
      :libraries="libraries"
      @close="closeAddModal"
      @added="onMediaAdded"
    />
</template>

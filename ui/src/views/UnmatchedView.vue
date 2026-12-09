<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute, RouterLink } from 'vue-router'
import { useI18n } from 'vue-i18n'
import {
  CircleCheck,
  ExternalLink,
  FileSearch,
  Film,
  FolderOpen,
  Link2,
  LoaderCircle,
  RefreshCw,
  Search,
  Trash2,
  Tv,
  X,
} from 'lucide-vue-next'
import { apiFetch, ApiError } from '@/lib/api'
import { formatApiError } from '@/i18n/errors'
import { useAuthStore } from '@/stores/auth'
import { Button } from '@/components/ui/button'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'

interface UnmatchedItem {
  id: string
  title: string
  year: number | null
  media_type: string
  library_id: string | null
  library_name: string | null
  folder_path: string | null
  sample_file: string | null
  file_count: number
  total_size_bytes: number
}

interface UnmatchedFile {
  file_id: string
  media_item_id: string
  media_title: string
  media_year: number | null
  media_type: string
  tmdb_id: number | null
  library_id: string
  library_name: string
  version_target_id: string
  version_label: string
  relative_path: string
  size_bytes: number
  resolution: string | null
  video_codec: string | null
  audio_codec: string | null
}

interface UnmatchedResponse {
  unmatched_items: UnmatchedItem[]
  unmatched_files: UnmatchedFile[]
  total_count: number
}

interface TmdbSearchResult {
  tmdb_id: number
  title: string
  year: number | null
  overview: string | null
  poster_url: string | null
  media_type: string
}

interface EpisodeOption {
  id: string
  season_number: number
  episode_number: number
  title: string | null
  air_date: string | null
}

interface SeasonDetail {
  season_number: number
  name: string | null
  episodes: EpisodeOption[]
}

interface MediaItemSeasonsResponse {
  id: string
  seasons: SeasonDetail[]
}

interface LibraryOption {
  id: string
  name: string
  media_type: string
}

const { t } = useI18n()
const route = useRoute()
const auth = useAuthStore()

const canManage = computed(() => auth.hasPermission('library.manage'))

const loading = ref(true)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

const libraries = ref<LibraryOption[]>([])
const selectedLibraryId = ref<string>('')
const activeTab = ref<'titles' | 'files'>('titles')

const unmatchedItems = ref<UnmatchedItem[]>([])
const unmatchedFiles = ref<UnmatchedFile[]>([])

// Inline TMDB search state (keyed by media_item id)
const expandedItemId = ref<string | null>(null)
const searchQueries = ref<Record<string, string>>({})
const searchResults = ref<Record<string, TmdbSearchResult[]>>({})
const searchingId = ref<string | null>(null)
const matchingId = ref<string | null>(null)
const itemErrors = ref<Record<string, string | null>>({})
const hasSearched = ref<Record<string, boolean>>({})

// Inline episode assignment state (keyed by file_id / media_item_id)
const seasonsCache = ref<Record<string, SeasonDetail[]>>({})
const loadingSeasonsFor = ref<Record<string, boolean>>({})
const selectedEpisodeByFile = ref<Record<string, string>>({})
const assigningFileId = ref<string | null>(null)
const fileErrors = ref<Record<string, string | null>>({})
const confirmDeleteFileId = ref<string | null>(null)
const deletingFileId = ref<string | null>(null)

const totalCount = computed(() => unmatchedItems.value.length + unmatchedFiles.value.length)

const tabs = computed<PageTabItem[]>(() => [
  {
    id: 'titles',
    label: t('unmatched.tabs.titles'),
    count: unmatchedItems.value.length,
  },
  {
    id: 'files',
    label: t('unmatched.tabs.files'),
    count: unmatchedFiles.value.length,
  },
])

function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let val = bytes
  let idx = 0
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024
    idx++
  }
  return `${val.toFixed(idx >= 2 ? 1 : 0)} ${units[idx]}`
}

function formatEpisodeLabel(ep: EpisodeOption): string {
  const s = String(ep.season_number).padStart(2, '0')
  const e = String(ep.episode_number).padStart(2, '0')
  const title = ep.title ? ` — ${ep.title}` : ''
  const date = ep.air_date ? ` (${ep.air_date})` : ''
  return `S${s}E${e}${title}${date}`
}

function suggestInitialQuery(item: UnmatchedItem): string {
  // If the folder title contains corrupted UTF-8 replacement chars, try deriving a cleaner query from the filename
  if (item.title.includes('\uFFFD') && item.sample_file) {
    const base = item.sample_file.split('/').pop() || item.sample_file
    const withoutExt = base.replace(/\.[^.]+$/, '')
    const withoutYear = withoutExt.replace(/\s*\(\d{4}\).*$/, '').trim()
    if (withoutYear) return withoutYear
  }
  return item.title
}

function notifyUnmatchedChanged() {
  window.dispatchEvent(new CustomEvent('marquee:unmatched-changed'))
}

async function loadLibraries() {
  try {
    libraries.value = await apiFetch<LibraryOption[]>('/api/v1/libraries')
  } catch {
    // non-fatal
  }
}

async function loadUnmatched() {
  loading.value = true
  error.value = null
  try {
    const qs = selectedLibraryId.value
      ? `?library_id=${encodeURIComponent(selectedLibraryId.value)}`
      : ''
    const data = await apiFetch<UnmatchedResponse>(`/api/v1/library/unmatched${qs}`)
    unmatchedItems.value = data.unmatched_items
    unmatchedFiles.value = data.unmatched_files

    // Auto-select the tab that has work to do if current tab is empty
    if (activeTab.value === 'titles' && data.unmatched_items.length === 0 && data.unmatched_files.length > 0) {
      activeTab.value = 'files'
    } else if (activeTab.value === 'files' && data.unmatched_files.length === 0 && data.unmatched_items.length > 0) {
      activeTab.value = 'titles'
    }
  } catch (err) {
    error.value =
      err instanceof ApiError
        ? formatApiError(err, 'unmatched.loadFailed')
        : t('unmatched.loadFailed')
  } finally {
    loading.value = false
  }
}

async function toggleMatchPanel(item: UnmatchedItem) {
  if (expandedItemId.value === item.id) {
    expandedItemId.value = null
    return
  }
  expandedItemId.value = item.id
  itemErrors.value[item.id] = null
  if (!searchQueries.value[item.id]) {
    searchQueries.value[item.id] = suggestInitialQuery(item)
  }
  if (!hasSearched.value[item.id]) {
    await runTmdbSearch(item)
  }
}

async function runTmdbSearch(item: UnmatchedItem) {
  const q = (searchQueries.value[item.id] || '').trim()
  if (!q) return
  searchingId.value = item.id
  itemErrors.value[item.id] = null
  try {
    const results = await apiFetch<TmdbSearchResult[]>(
      `/api/v1/library/tmdb/search?media_type=${encodeURIComponent(item.media_type)}&q=${encodeURIComponent(q)}`,
    )
    searchResults.value[item.id] = results
    hasSearched.value[item.id] = true
  } catch (err) {
    itemErrors.value[item.id] =
      err instanceof ApiError
        ? formatApiError(err, 'unmatched.searchFailed')
        : t('unmatched.searchFailed')
  } finally {
    searchingId.value = null
  }
}

async function commitTitleMatch(item: UnmatchedItem, candidate: TmdbSearchResult) {
  matchingId.value = `${item.id}:${candidate.tmdb_id}`
  itemErrors.value[item.id] = null
  notice.value = null
  try {
    const matched = await apiFetch<{ id?: string }>(
      `/api/v1/library/items/${encodeURIComponent(item.id)}/match`,
      {
        method: 'POST',
        body: JSON.stringify({ tmdb_id: candidate.tmdb_id }),
      },
    )
    unmatchedItems.value = unmatchedItems.value.filter((i) => i.id !== item.id)
    if (expandedItemId.value === item.id) {
      expandedItemId.value = null
    }
    const targetLabel = candidate.year ? `${candidate.title} (${candidate.year})` : candidate.title
    notice.value =
      matched?.id && matched.id !== item.id
        ? t('unmatched.matchMerged', { source: item.title, target: targetLabel })
        : t('unmatched.matchCommitted', { source: item.title, target: targetLabel })
    // Refresh in case matching a TV show populated episodes for unmatched files
    if (item.media_type !== 'movies') {
      delete seasonsCache.value[item.id]
      await loadUnmatched()
    }
    notifyUnmatchedChanged()
  } catch (err) {
    itemErrors.value[item.id] =
      err instanceof ApiError
        ? formatApiError(err, 'unmatched.matchFailed')
        : t('unmatched.matchFailed')
  } finally {
    matchingId.value = null
  }
}

async function ensureSeasonsLoaded(mediaItemId: string) {
  if (seasonsCache.value[mediaItemId] || loadingSeasonsFor.value[mediaItemId]) return
  loadingSeasonsFor.value[mediaItemId] = true
  try {
    const detail = await apiFetch<MediaItemSeasonsResponse>(
      `/api/v1/library/items/${encodeURIComponent(mediaItemId)}`,
    )
    seasonsCache.value[mediaItemId] = detail.seasons || []
  } catch {
    seasonsCache.value[mediaItemId] = []
  } finally {
    loadingSeasonsFor.value[mediaItemId] = false
  }
}

async function assignEpisode(f: UnmatchedFile) {
  const episodeId = selectedEpisodeByFile.value[f.file_id]
  if (!episodeId) return
  assigningFileId.value = f.file_id
  fileErrors.value[f.file_id] = null
  notice.value = null
  try {
    await apiFetch(
      `/api/v1/library/items/${encodeURIComponent(f.media_item_id)}/files/${encodeURIComponent(f.file_id)}`,
      {
        method: 'PATCH',
        body: JSON.stringify({ episode_id: episodeId }),
      },
    )
    unmatchedFiles.value = unmatchedFiles.value.filter((x) => x.file_id !== f.file_id)
    notice.value = t('unmatched.fileAssigned', { path: f.relative_path })
    notifyUnmatchedChanged()
  } catch (err) {
    fileErrors.value[f.file_id] =
      err instanceof ApiError
        ? formatApiError(err, 'unmatched.assignFailed')
        : t('unmatched.assignFailed')
  } finally {
    assigningFileId.value = null
  }
}

async function deleteUnmatchedFile(f: UnmatchedFile) {
  deletingFileId.value = f.file_id
  fileErrors.value[f.file_id] = null
  notice.value = null
  try {
    await apiFetch(
      `/api/v1/library/items/${encodeURIComponent(f.media_item_id)}/files/${encodeURIComponent(f.file_id)}`,
      { method: 'DELETE' },
    )
    unmatchedFiles.value = unmatchedFiles.value.filter((x) => x.file_id !== f.file_id)
    confirmDeleteFileId.value = null
    notice.value = t('unmatched.fileDeleted', { path: f.relative_path })
    notifyUnmatchedChanged()
  } catch (err) {
    fileErrors.value[f.file_id] =
      err instanceof ApiError
        ? formatApiError(err, 'unmatched.deleteFailed')
        : t('unmatched.deleteFailed')
  } finally {
    deletingFileId.value = null
  }
}

function jumpToShowInTitles(mediaItemId: string) {
  activeTab.value = 'titles'
  const match = unmatchedItems.value.find((i) => i.id === mediaItemId)
  if (match) {
    void toggleMatchPanel(match)
  }
}

watch(selectedLibraryId, () => {
  void loadUnmatched()
})

onMounted(async () => {
  const libParam = typeof route.query.library_id === 'string' ? route.query.library_id : ''
  if (libParam) {
    selectedLibraryId.value = libParam
  }
  const tabParam = typeof route.query.tab === 'string' ? route.query.tab : ''
  if (tabParam === 'files' || tabParam === 'titles') {
    activeTab.value = tabParam
  }
  await Promise.all([loadLibraries(), loadUnmatched()])
})
</script>

<template>
  <div class="space-y-6">
    <!-- Page Header -->
    <div class="flex flex-col gap-3 border-b pb-4 sm:flex-row sm:items-end sm:justify-between">
      <div class="min-w-0">
        <h1 class="text-xl font-semibold tracking-tight">{{ t('unmatched.title') }}</h1>
        <p class="mt-0.5 text-sm text-muted-foreground">
          {{ t('unmatched.subtitle', { count: totalCount }) }}
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-2 shrink-0">
        <select
          v-if="libraries.length > 0"
          v-model="selectedLibraryId"
          :aria-label="t('unmatched.filterLibrary')"
          class="h-10 rounded-md border border-input bg-background px-3 text-base sm:h-8 sm:text-sm"
        >
          <option value="">{{ t('unmatched.allLibraries') }}</option>
          <option v-for="lib in libraries" :key="lib.id" :value="lib.id">
            {{ lib.name }}
          </option>
        </select>
        <Button
          size="sm"
          variant="outline"
          class="h-10 sm:h-8"
          :disabled="loading"
          @click="loadUnmatched"
        >
          <RefreshCw class="mr-1.5 size-3.5" :class="{ 'animate-spin': loading }" />
          {{ t('common.refresh') }}
        </Button>
      </div>
    </div>

    <!-- Error / Notice Banners -->
    <div
      v-if="error"
      role="alert"
      class="rounded-lg border border-destructive/40 bg-destructive/10 px-4 py-2.5 text-sm text-destructive"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      role="status"
      class="flex items-center justify-between gap-2 rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-400"
    >
      <span class="min-w-0 break-words">{{ notice }}</span>
      <button
        type="button"
        class="shrink-0 rounded p-1 hover:bg-emerald-500/20"
        :aria-label="t('common.dismiss')"
        @click="notice = null"
      >
        <X class="size-4" />
      </button>
    </div>

    <!-- Tabs -->
    <PageTabs
      v-model="activeTab"
      :tabs="tabs"
      :aria-label="t('unmatched.title')"
    />

    <!-- Loading state -->
    <div v-if="loading" class="flex items-center justify-center py-12 text-sm text-muted-foreground">
      <LoaderCircle class="mr-2 size-4 animate-spin" />
      {{ t('common.loading') }}
    </div>

    <!-- TAB 1: Unmatched Titles (tmdb_id is null) -->
    <div v-else-if="activeTab === 'titles'" class="space-y-3">
      <Card v-if="unmatchedItems.length === 0">
        <CardContent class="flex flex-col items-center justify-center gap-2 py-12 text-center">
          <CircleCheck class="size-8 text-emerald-600 dark:text-emerald-400" />
          <p class="text-sm font-medium">{{ t('unmatched.emptyTitlesHeading') }}</p>
          <p class="max-w-md text-xs text-muted-foreground">
            {{ t('unmatched.emptyTitlesBody') }}
          </p>
        </CardContent>
      </Card>

      <Card v-for="item in unmatchedItems" :key="item.id" class="overflow-hidden">
        <CardContent class="p-4 space-y-3">
          <div class="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
            <div class="min-w-0 space-y-1.5">
              <div class="flex flex-wrap items-center gap-2">
                <Film v-if="item.media_type === 'movies'" class="size-4 shrink-0 text-muted-foreground" />
                <Tv v-else class="size-4 shrink-0 text-muted-foreground" />
                <span class="font-semibold text-sm break-words">
                  {{ item.title }}
                </span>
                <span v-if="item.year" class="text-xs text-muted-foreground">({{ item.year }})</span>
                <Badge v-if="item.library_name" variant="secondary" class="text-[11px]">
                  {{ item.library_name }}
                </Badge>
                <Badge variant="outline" class="text-[11px] capitalize">
                  {{ item.media_type }}
                </Badge>
                <span class="text-xs text-muted-foreground">
                  {{ t('unmatched.fileStats', { count: item.file_count, size: formatBytes(item.total_size_bytes) }) }}
                </span>
              </div>

              <div v-if="item.folder_path" class="flex items-start gap-1.5 text-xs text-muted-foreground">
                <FolderOpen class="mt-0.5 size-3.5 shrink-0" />
                <span class="min-w-0 font-mono break-all">{{ item.folder_path }}</span>
              </div>
              <div v-if="item.sample_file" class="flex items-start gap-1.5 text-xs text-muted-foreground">
                <FileSearch class="mt-0.5 size-3.5 shrink-0" />
                <span class="min-w-0 font-mono break-all">{{ item.sample_file }}</span>
              </div>
            </div>

            <div class="flex flex-wrap items-center gap-2 shrink-0">
              <Button
                v-if="canManage"
                size="sm"
                :variant="expandedItemId === item.id ? 'secondary' : 'default'"
                class="h-10 sm:h-8"
                @click="toggleMatchPanel(item)"
              >
                <Search class="mr-1.5 size-3.5" />
                {{ expandedItemId === item.id ? t('unmatched.hideSearch') : t('unmatched.findMatch') }}
              </Button>
              <Button size="sm" variant="outline" class="h-10 sm:h-8" as-child>
                <RouterLink :to="`/media/${item.id}`">
                  <ExternalLink class="mr-1.5 size-3.5" />
                  {{ t('unmatched.openItem') }}
                </RouterLink>
              </Button>
            </div>
          </div>

          <!-- Inline TMDB Search & Commit Drawer -->
          <div
            v-if="expandedItemId === item.id"
            class="rounded-lg border bg-muted/30 p-3 space-y-3"
          >
            <form
              class="flex flex-col gap-2 sm:flex-row sm:items-center"
              @submit.prevent="runTmdbSearch(item)"
            >
              <Input
                v-model="searchQueries[item.id]"
                type="text"
                :placeholder="t('unmatched.searchPlaceholder')"
                class="h-10 flex-1 text-base sm:h-8 sm:text-sm"
              />
              <Button
                type="submit"
                size="sm"
                class="h-10 sm:h-8 shrink-0"
                :disabled="searchingId === item.id || !(searchQueries[item.id] || '').trim()"
              >
                <LoaderCircle v-if="searchingId === item.id" class="mr-1.5 size-3.5 animate-spin" />
                <Search v-else class="mr-1.5 size-3.5" />
                {{ t('unmatched.searchTmdb') }}
              </Button>
            </form>

            <div
              v-if="itemErrors[item.id]"
              role="alert"
              class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive break-words"
            >
              {{ itemErrors[item.id] }}
            </div>

            <div
              v-if="searchingId === item.id"
              class="flex items-center py-4 text-xs text-muted-foreground"
            >
              <LoaderCircle class="mr-2 size-3.5 animate-spin" />
              {{ t('unmatched.searchingTmdb') }}
            </div>

            <div
              v-else-if="hasSearched[item.id] && (searchResults[item.id]?.length ?? 0) === 0"
              class="py-3 text-xs text-muted-foreground"
            >
              {{ t('unmatched.noTmdbResults') }}
            </div>

            <div
              v-else-if="(searchResults[item.id]?.length ?? 0) > 0"
              class="divide-y rounded-md border bg-background"
            >
              <div
                v-for="cand in searchResults[item.id]"
                :key="cand.tmdb_id"
                class="flex flex-col gap-3 p-3 sm:flex-row sm:items-center sm:justify-between"
              >
                <div class="flex min-w-0 items-start gap-3">
                  <img
                    v-if="cand.poster_url"
                    :src="cand.poster_url"
                    :alt="cand.title"
                    class="h-16 w-11 shrink-0 rounded object-cover bg-muted"
                    loading="lazy"
                  />
                  <div
                    v-else
                    class="flex h-16 w-11 shrink-0 items-center justify-center rounded bg-muted text-muted-foreground"
                  >
                    <Film v-if="item.media_type === 'movies'" class="size-4" />
                    <Tv v-else class="size-4" />
                  </div>
                  <div class="min-w-0 space-y-1">
                    <div class="flex flex-wrap items-center gap-1.5">
                      <span class="text-sm font-medium break-words">{{ cand.title }}</span>
                      <span v-if="cand.year" class="text-xs text-muted-foreground">({{ cand.year }})</span>
                      <Badge variant="outline" class="font-mono text-[10px]">
                        TMDB #{{ cand.tmdb_id }}
                      </Badge>
                    </div>
                    <p v-if="cand.overview" class="line-clamp-2 text-xs text-muted-foreground">
                      {{ cand.overview }}
                    </p>
                  </div>
                </div>

                <Button
                  size="sm"
                  class="h-10 sm:h-8 shrink-0"
                  :disabled="matchingId !== null"
                  @click="commitTitleMatch(item, cand)"
                >
                  <LoaderCircle
                    v-if="matchingId === `${item.id}:${cand.tmdb_id}`"
                    class="mr-1.5 size-3.5 animate-spin"
                  />
                  <Link2 v-else class="mr-1.5 size-3.5" />
                  {{ t('unmatched.commitMatch') }}
                </Button>
              </div>
            </div>
          </div>
        </CardContent>
      </Card>
    </div>

    <!-- TAB 2: Unmatched Episode Files (episode_id is null on TV/Anime) -->
    <div v-else class="space-y-3">
      <Card v-if="unmatchedFiles.length === 0">
        <CardContent class="flex flex-col items-center justify-center gap-2 py-12 text-center">
          <CircleCheck class="size-8 text-emerald-600 dark:text-emerald-400" />
          <p class="text-sm font-medium">{{ t('unmatched.emptyFilesHeading') }}</p>
          <p class="max-w-md text-xs text-muted-foreground">
            {{ t('unmatched.emptyFilesBody') }}
          </p>
        </CardContent>
      </Card>

      <Card v-for="f in unmatchedFiles" :key="f.file_id">
        <CardContent class="p-4 space-y-3">
          <div class="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
            <div class="min-w-0 space-y-1.5">
              <div class="flex flex-wrap items-center gap-2">
                <Tv class="size-4 shrink-0 text-muted-foreground" />
                <RouterLink
                  :to="`/media/${f.media_item_id}`"
                  class="font-semibold text-sm hover:underline break-words"
                >
                  {{ f.media_title }}
                </RouterLink>
                <span v-if="f.media_year" class="text-xs text-muted-foreground">({{ f.media_year }})</span>
                <Badge variant="secondary" class="text-[11px]">{{ f.library_name }}</Badge>
                <Badge v-if="f.resolution" variant="outline" class="text-[11px]">{{ f.resolution }}</Badge>
                <Badge v-if="f.video_codec" variant="outline" class="text-[11px]">{{ f.video_codec }}</Badge>
                <span class="text-xs text-muted-foreground">{{ formatBytes(f.size_bytes) }}</span>
              </div>
              <p class="font-mono text-xs text-muted-foreground break-all">
                {{ f.relative_path }}
              </p>
            </div>

            <div class="flex flex-wrap items-center gap-2 shrink-0">
              <Button size="sm" variant="outline" class="h-10 sm:h-8" as-child>
                <RouterLink :to="`/media/${f.media_item_id}`">
                  <ExternalLink class="mr-1.5 size-3.5" />
                  {{ t('unmatched.openShow') }}
                </RouterLink>
              </Button>
            </div>
          </div>

          <div
            v-if="fileErrors[f.file_id]"
            role="alert"
            class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive break-words"
          >
            {{ fileErrors[f.file_id] }}
          </div>

          <!-- Parent show needs TMDB match first -->
          <div
            v-if="!f.tmdb_id"
            class="flex flex-col gap-2 rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs text-amber-800 dark:text-amber-300 sm:flex-row sm:items-center sm:justify-between"
          >
            <span>{{ t('unmatched.matchShowFirst') }}</span>
            <Button
              v-if="canManage"
              size="sm"
              variant="outline"
              class="h-10 sm:h-7 shrink-0"
              @click="jumpToShowInTitles(f.media_item_id)"
            >
              {{ t('unmatched.goToTitleMatch') }}
            </Button>
          </div>

          <!-- Episode assignment controls -->
          <div
            v-else-if="canManage"
            class="flex flex-col gap-2 sm:flex-row sm:items-center"
          >
            <select
              v-model="selectedEpisodeByFile[f.file_id]"
              :aria-label="t('unmatched.selectEpisode')"
              class="h-10 flex-1 min-w-0 rounded-md border border-input bg-background px-3 text-base sm:h-8 sm:text-sm"
              @focus="ensureSeasonsLoaded(f.media_item_id)"
              @mousedown="ensureSeasonsLoaded(f.media_item_id)"
            >
              <option value="">
                {{
                  loadingSeasonsFor[f.media_item_id]
                    ? t('common.loading')
                    : t('unmatched.selectEpisodePlaceholder')
                }}
              </option>
              <optgroup
                v-for="season in seasonsCache[f.media_item_id] || []"
                :key="season.season_number"
                :label="season.name || (season.season_number === 0 ? t('unmatched.specials') : t('unmatched.seasonNumber', { num: season.season_number }))"
              >
                <option
                  v-for="ep in season.episodes"
                  :key="ep.id"
                  :value="ep.id"
                >
                  {{ formatEpisodeLabel(ep) }}
                </option>
              </optgroup>
            </select>

            <div class="flex flex-wrap items-center gap-2 shrink-0">
              <Button
                size="sm"
                class="h-10 sm:h-8"
                :disabled="!selectedEpisodeByFile[f.file_id] || assigningFileId === f.file_id"
                @click="assignEpisode(f)"
              >
                <LoaderCircle v-if="assigningFileId === f.file_id" class="mr-1.5 size-3.5 animate-spin" />
                <Link2 v-else class="mr-1.5 size-3.5" />
                {{ t('unmatched.assignEpisode') }}
              </Button>

              <template v-if="confirmDeleteFileId === f.file_id">
                <Button
                  size="sm"
                  variant="destructive"
                  class="h-10 sm:h-8"
                  :disabled="deletingFileId === f.file_id"
                  @click="deleteUnmatchedFile(f)"
                >
                  <LoaderCircle v-if="deletingFileId === f.file_id" class="mr-1.5 size-3.5 animate-spin" />
                  {{ t('unmatched.confirmDelete') }}
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  class="h-10 sm:h-8"
                  @click="confirmDeleteFileId = null"
                >
                  {{ t('common.cancel') }}
                </Button>
              </template>
              <Button
                v-else
                size="sm"
                variant="outline"
                class="h-10 sm:h-8 text-destructive hover:text-destructive"
                :aria-label="t('unmatched.deleteFile')"
                @click="confirmDeleteFileId = f.file_id"
              >
                <Trash2 class="mr-1.5 size-3.5" />
                {{ t('unmatched.deleteFile') }}
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>
    </div>
  </div>
</template>

<script setup lang="ts">
import {
  ArrowLeft,
  ArrowRight,
  Check,
  ExternalLink,
  FileVideo,
  Film,
  FolderSync,
  HardDrive,
  Layers,
  Search,
  Sparkles,
  Tv,
  Wrench,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import AppShell from '@/components/AppShell.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { ApiError, apiFetch } from '@/lib/api'

interface MediaFile {
  id: string
  episode_id: string | null
  relative_path: string
  size_bytes: number
  resolution: string | null
  video_codec: string | null
  hdr_format: string | null
  audio_codec: string | null
  audio_channels: string | null
  release_group: string | null
  quality_source: string | null
}

interface VersionTarget {
  id: string
  library_id: string
  label: string
  folder_path: string
  monitored: boolean
  edition: string | null
  files: MediaFile[]
}

interface EpisodeItem {
  id: string
  season_number: number
  episode_number: number
  absolute_number: number | null
  title: string | null
  air_date: string | null
  has_file: boolean
}

interface SeasonItem {
  id: string
  season_number: number
  name: string | null
  air_date: string | null
  episodes: EpisodeItem[]
}

interface MediaItemDetail {
  id: string
  media_type: string
  tmdb_id: number | null
  tvdb_id: number | null
  imdb_id: string | null
  title: string
  year: number | null
  overview: string | null
  poster_url: string | null
  backdrop_url: string | null
  runtime_mins: number | null
  genres: string[]
  content_rating: string | null
  status: string
  versions: VersionTarget[]
  seasons: SeasonItem[]
}

interface TmdbResult {
  tmdb_id: number
  title: string
  year: number | null
  poster_url: string | null
}

interface OrganizePlan {
  media_file_id: string
  current_relative_path: string
  target_relative_path: string
  status: string
  reason: string | null
  sidecars: { current_path: string; target_path: string }[]
}

interface OrganizePreview {
  total_files: number
  changes_count: number
  conflicts_count: number
  missing_count: number
  items: OrganizePlan[]
}

const route = useRoute()
const item = ref<MediaItemDetail | null>(null)
const error = ref<string | null>(null)
const activeVersionId = ref<string>('')

// Fix Match state
const showFixMatch = ref(false)
const matchQuery = ref('')
const matchResults = ref<TmdbResult[]>([])
const matching = ref(false)

// Organize / Rename state
const showOrganize = ref(false)
const organizePreview = ref<OrganizePreview | null>(null)
const loadingOrganize = ref(false)
const applyingOrganize = ref(false)
const organizeNotice = ref<string | null>(null)

const activeVersion = computed<VersionTarget | null>(() => {
  if (!item.value || item.value.versions.length === 0) return null
  return (
    item.value.versions.find((v) => v.id === activeVersionId.value) ??
    item.value.versions[0]
  )
})

const totalBytes = computed(() => {
  if (!item.value) return 0
  return item.value.versions.reduce(
    (sum, v) => sum + v.files.reduce((fs, f) => fs + f.size_bytes, 0),
    0,
  )
})

const totalFileCount = computed(() => {
  if (!item.value) return 0
  return item.value.versions.reduce((sum, v) => sum + v.files.length, 0)
})

const versionsWithFiles = computed(() => {
  if (!item.value) return 0
  return item.value.versions.filter((v) => v.files.length > 0).length
})

const isAnyMonitored = computed(
  () => item.value?.versions.some((v) => v.monitored) ?? false,
)

const tmdbExternalUrl = computed(() => {
  if (!item.value?.tmdb_id) return null
  const kind = item.value.media_type === 'movies' ? 'movie' : 'tv'
  return `https://www.themoviedb.org/${kind}/${item.value.tmdb_id}`
})

const imdbExternalUrl = computed(() => {
  if (!item.value?.imdb_id) return null
  return `https://www.imdb.com/title/${item.value.imdb_id}`
})

function formatSize(bytes: number): string {
  if (bytes <= 0) return '0 B'
  const gb = bytes / (1024 * 1024 * 1024)
  if (gb >= 1) return `${gb.toFixed(2)} GB`
  const mb = bytes / (1024 * 1024)
  return `${mb.toFixed(1)} MB`
}

function versionBytes(v: VersionTarget): number {
  return v.files.reduce((sum, f) => sum + f.size_bytes, 0)
}

function formatRuntime(mins: number | null): string | null {
  if (!mins || mins <= 0) return null
  const h = Math.floor(mins / 60)
  const m = mins % 60
  if (h === 0) return `${m}m`
  if (m === 0) return `${h}h`
  return `${h}h ${m}m`
}

function formatStatus(status: string): string {
  if (!status) return 'Unknown'
  return status.charAt(0).toUpperCase() + status.slice(1)
}

function pad2(n: number): string {
  return String(n).padStart(2, '0')
}

function iconForType(mediaType: string) {
  switch (mediaType) {
    case 'tv':
      return Tv
    case 'anime':
      return Sparkles
    default:
      return Film
  }
}

async function load() {
  error.value = null
  showFixMatch.value = false
  showOrganize.value = false
  organizePreview.value = null
  organizeNotice.value = null
  try {
    const loaded = await apiFetch<MediaItemDetail>(`/api/v1/library/items/${route.params.id}`)
    item.value = loaded
    matchQuery.value = loaded.title
    if (
      loaded.versions.length > 0 &&
      !loaded.versions.some((v) => v.id === activeVersionId.value)
    ) {
      activeVersionId.value = loaded.versions[0].id
    }
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load media item'
  }
}

async function searchFixMatch() {
  if (!item.value || !matchQuery.value.trim()) return
  error.value = null
  try {
    matchResults.value = await apiFetch<TmdbResult[]>(
      `/api/v1/library/tmdb/search?media_type=${item.value.media_type}&q=${encodeURIComponent(matchQuery.value.trim())}`,
    )
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'TMDB search failed'
  }
}

async function applyFixMatch(tmdbId: number) {
  if (!item.value) return
  matching.value = true
  error.value = null
  try {
    item.value = await apiFetch<MediaItemDetail>(`/api/v1/library/items/${item.value.id}/match`, {
      method: 'POST',
      body: JSON.stringify({ tmdb_id: tmdbId }),
    })
    showFixMatch.value = false
    matchResults.value = []
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Fix Match failed'
  } finally {
    matching.value = false
  }
}

async function toggleOrganize() {
  showOrganize.value = !showOrganize.value
  if (showOrganize.value) {
    showFixMatch.value = false
    if (item.value) {
      await loadOrganizePreview()
    }
  }
}

function toggleFixMatch() {
  showFixMatch.value = !showFixMatch.value
  if (showFixMatch.value) {
    showOrganize.value = false
  }
}

async function loadOrganizePreview() {
  if (!item.value) return
  loadingOrganize.value = true
  error.value = null
  try {
    organizePreview.value = await apiFetch<OrganizePreview>(
      '/api/v1/media-management/organize/preview',
      {
        method: 'POST',
        body: JSON.stringify({ media_item_id: item.value.id }),
      },
    )
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to preview rename'
  } finally {
    loadingOrganize.value = false
  }
}

async function applyOrganize() {
  if (!item.value) return
  applyingOrganize.value = true
  error.value = null
  organizeNotice.value = null
  try {
    const res = await apiFetch<{ renamed: number; sidecars_moved: number; failed: number; errors: string[] }>(
      '/api/v1/media-management/organize/apply',
      {
        method: 'POST',
        body: JSON.stringify({ media_item_id: item.value.id }),
      },
    )
    organizeNotice.value = `Renamed ${res.renamed} file(s)${res.sidecars_moved > 0 ? ` and ${res.sidecars_moved} sidecar(s)` : ''}.`
    if (res.errors.length > 0) {
      error.value = res.errors.join(' · ')
    }
    await load()
    showOrganize.value = true
    await loadOrganizePreview()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to rename files'
  } finally {
    applyingOrganize.value = false
  }
}

onMounted(load)
watch(() => route.params.id, load)
</script>

<template>
  <AppShell :title="item?.title ?? 'Media Details'">
    <div class="mx-auto max-w-6xl space-y-6">
      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
      >
        {{ error }}
      </div>

      <template v-if="item">
        <!-- Cinematic Backdrop Hero -->
        <section class="relative overflow-hidden rounded-xl border bg-card">
          <!-- Backdrop Layer -->
          <div class="pointer-events-none absolute inset-0">
            <img
              v-if="item.backdrop_url"
              :src="item.backdrop_url"
              :alt="`${item.title} backdrop`"
              class="h-full w-full object-cover object-center opacity-35"
            />
            <div
              v-else
              class="h-full w-full opacity-40"
              style="background: radial-gradient(ellipse at 75% 20%, rgba(217, 119, 6, 0.25), transparent 60%), radial-gradient(ellipse at 20% 70%, rgba(59, 130, 246, 0.16), transparent 60%)"
            />
            <div class="absolute inset-0 bg-gradient-to-t from-background via-background/85 to-background/30" />
          </div>

          <div class="relative z-10 p-5 sm:p-6">
            <!-- Top Breadcrumb Row -->
            <div class="mb-5 flex items-center justify-between gap-3">
              <RouterLink to="/">
                <Button size="sm" variant="ghost" class="bg-background/50 backdrop-blur-xs hover:bg-background/80">
                  <ArrowLeft class="size-4" />
                  Back to Library
                </Button>
              </RouterLink>

              <div class="flex flex-wrap items-center gap-1.5">
                <a
                  v-if="tmdbExternalUrl"
                  :href="tmdbExternalUrl"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="inline-flex items-center gap-1 rounded-md border bg-background/60 px-2 py-1 font-mono text-[11px] text-muted-foreground backdrop-blur-xs transition-colors hover:text-foreground"
                >
                  TMDB #{{ item.tmdb_id }}
                  <ExternalLink class="size-3" />
                </a>
                <a
                  v-if="imdbExternalUrl"
                  :href="imdbExternalUrl"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="inline-flex items-center gap-1 rounded-md border bg-background/60 px-2 py-1 font-mono text-[11px] text-muted-foreground backdrop-blur-xs transition-colors hover:text-foreground"
                >
                  {{ item.imdb_id }}
                  <ExternalLink class="size-3" />
                </a>
              </div>
            </div>

            <!-- Poster + Hero Details -->
            <div class="flex flex-col gap-6 sm:flex-row sm:items-end">
              <div class="h-52 w-36 shrink-0 overflow-hidden rounded-lg border bg-muted shadow-xl sm:h-60 sm:w-40">
                <img
                  v-if="item.poster_url"
                  :src="item.poster_url"
                  :alt="item.title"
                  class="h-full w-full object-cover"
                />
                <div v-else class="flex h-full flex-col items-center justify-center gap-2 p-4 text-center text-xs text-muted-foreground">
                  <component :is="iconForType(item.media_type)" class="size-8 opacity-50" />
                  <span>{{ item.title }}</span>
                </div>
              </div>

              <div class="min-w-0 flex-1 space-y-3">
                <!-- Status & Quick Meta Strip -->
                <div class="flex flex-wrap items-center gap-2 text-xs">
                  <Badge
                    v-if="totalFileCount > 0"
                    variant="secondary"
                    class="bg-emerald-500/15 text-emerald-400"
                  >
                    Available ({{ versionsWithFiles }} {{ versionsWithFiles === 1 ? 'Version' : 'Versions' }})
                  </Badge>
                  <Badge v-else variant="outline" class="text-muted-foreground">
                    No Files On Disk
                  </Badge>
                  <Badge variant="outline" class="uppercase">{{ item.media_type }}</Badge>
                  <Badge v-if="item.content_rating" variant="outline">{{ item.content_rating }}</Badge>
                  <span v-if="formatRuntime(item.runtime_mins)" class="text-muted-foreground">
                    {{ formatRuntime(item.runtime_mins) }}
                  </span>
                </div>

                <!-- Title & Genres -->
                <div>
                  <h1 class="text-2xl font-bold tracking-tight sm:text-3xl">
                    {{ item.title }}
                    <span v-if="item.year" class="font-normal text-muted-foreground">
                      ({{ item.year }})
                    </span>
                  </h1>
                  <div v-if="item.genres.length > 0" class="mt-2 flex flex-wrap gap-1.5">
                    <Badge
                      v-for="g in item.genres"
                      :key="g"
                      variant="secondary"
                      class="bg-background/70 text-[11px] backdrop-blur-xs"
                    >
                      {{ g }}
                    </Badge>
                  </div>
                </div>

                <!-- Overview -->
                <p v-if="item.overview" class="max-w-3xl text-sm leading-relaxed text-muted-foreground">
                  {{ item.overview }}
                </p>

                <!-- Primary Action Bar -->
                <div class="flex flex-wrap items-center gap-2 pt-1">
                  <Button size="sm" variant="outline" @click="toggleOrganize">
                    <FolderSync class="size-3.5" />
                    Organize / Rename
                  </Button>
                  <Button size="sm" variant="outline" @click="toggleFixMatch">
                    <Wrench class="size-3.5" />
                    Fix Match
                  </Button>
                </div>
              </div>
            </div>
          </div>
        </section>

        <!-- Organize / Rename Drawer -->
        <Card v-if="showOrganize">
          <CardHeader class="flex-row items-start justify-between gap-2 space-y-0">
            <div>
              <CardTitle class="text-base">Organize &amp; Rename Files</CardTitle>
              <CardDescription>
                Preview and apply your Media Management naming templates to this title's files and sidecars.
              </CardDescription>
            </div>
            <div class="flex items-center gap-2">
              <Button
                v-if="organizePreview && organizePreview.changes_count > 0"
                size="sm"
                :disabled="applyingOrganize"
                @click="applyOrganize"
              >
                {{ applyingOrganize ? 'Renaming…' : `Rename ${organizePreview.changes_count} File(s)` }}
              </Button>
              <Button size="icon" variant="ghost" @click="showOrganize = false">
                <X class="size-4" />
              </Button>
            </div>
          </CardHeader>
          <CardContent class="space-y-3 text-xs">
            <div
              v-if="organizeNotice"
              class="rounded-md border border-emerald-500/40 bg-emerald-500/10 p-2.5 text-emerald-300"
            >
              {{ organizeNotice }}
            </div>
            <p v-if="loadingOrganize" class="text-muted-foreground">Calculating rename preview…</p>
            <template v-else-if="organizePreview">
              <div
                v-if="organizePreview.items.filter((p) => p.status !== 'unchanged').length > 0"
                class="divide-y rounded-md border"
              >
                <div
                  v-for="plan in organizePreview.items.filter((p) => p.status !== 'unchanged')"
                  :key="plan.media_file_id"
                  class="space-y-1 p-2.5"
                >
                  <div class="flex items-center justify-between gap-2">
                    <span class="font-mono text-[11px] text-muted-foreground break-all">
                      {{ plan.current_relative_path }}
                    </span>
                    <Badge
                      :variant="plan.status === 'ready' ? 'success' : 'destructive'"
                      class="shrink-0 text-[10px] uppercase"
                    >
                      {{ plan.status }}
                    </Badge>
                  </div>
                  <div class="flex items-start gap-1.5 font-mono text-[11px] text-emerald-300 break-all">
                    <ArrowRight class="mt-0.5 size-3 shrink-0" />
                    <span>{{ plan.target_relative_path }}</span>
                  </div>
                  <div v-if="plan.sidecars.length > 0" class="text-[11px] text-muted-foreground">
                    + {{ plan.sidecars.length }} sidecar file(s)
                  </div>
                  <div v-if="plan.reason" class="text-[11px] text-destructive">{{ plan.reason }}</div>
                </div>
              </div>
              <p v-else class="text-muted-foreground">
                All files for this title already match your configured naming templates.
              </p>
            </template>
          </CardContent>
        </Card>

        <!-- Fix Match Drawer -->
        <Card v-if="showFixMatch">
          <CardHeader class="flex-row items-start justify-between gap-2 space-y-0">
            <div>
              <CardTitle class="text-base">Fix TMDB Match</CardTitle>
              <CardDescription>Search TMDB to re-link this title and refresh metadata/episodes.</CardDescription>
            </div>
            <Button size="icon" variant="ghost" @click="showFixMatch = false">
              <X class="size-4" />
            </Button>
          </CardHeader>
          <CardContent class="space-y-3">
            <div class="flex gap-2">
              <Input v-model="matchQuery" @keyup.enter="searchFixMatch" />
              <Button size="sm" @click="searchFixMatch">
                <Search class="size-3.5" />
                Search
              </Button>
            </div>
            <div v-if="matchResults.length > 0" class="divide-y rounded-md border text-sm">
              <div
                v-for="r in matchResults.slice(0, 6)"
                :key="r.tmdb_id"
                class="flex items-center justify-between gap-3 px-3 py-2"
              >
                <div>
                  <span class="font-medium">{{ r.title }}</span>
                  <span v-if="r.year" class="ml-1.5 text-xs text-muted-foreground">({{ r.year }})</span>
                  <span class="ml-2 font-mono text-xs text-muted-foreground">#{{ r.tmdb_id }}</span>
                </div>
                <Button size="sm" variant="outline" :disabled="matching" @click="applyFixMatch(r.tmdb_id)">
                  <Check class="size-3.5" />
                  Select
                </Button>
              </div>
            </div>
          </CardContent>
        </Card>

        <!-- Main Content + Right Metadata Rail -->
        <div class="grid gap-6 lg:grid-cols-[1fr_260px]">
          <div class="min-w-0 space-y-6">
            <!-- Version Target Switcher + Active Version Files -->
            <section v-if="item.versions.length > 0" class="space-y-3">
              <div class="flex flex-wrap items-center justify-between gap-2 border-b pb-3">
                <div class="flex flex-wrap items-center gap-1.5">
                  <button
                    v-for="v in item.versions"
                    :key="v.id"
                    type="button"
                    class="inline-flex items-center gap-2 rounded-md border px-3 py-1.5 text-xs font-medium transition-colors cursor-pointer"
                    :class="
                      activeVersion?.id === v.id
                        ? 'border-primary bg-primary text-primary-foreground'
                        : 'bg-card text-muted-foreground hover:text-foreground'
                    "
                    @click="activeVersionId = v.id"
                  >
                    <Layers class="size-3.5" />
                    <span>{{ v.label }}</span>
                    <span v-if="v.edition" class="opacity-80">· {{ v.edition }}</span>
                    <span
                      v-if="versionBytes(v) > 0"
                      class="rounded-full px-1.5 py-0.5 text-[10px]"
                      :class="
                        activeVersion?.id === v.id
                          ? 'bg-primary-foreground/20 text-primary-foreground'
                          : 'bg-muted text-muted-foreground'
                      "
                    >
                      {{ formatSize(versionBytes(v)) }}
                    </span>
                  </button>
                </div>
              </div>

              <Card v-if="activeVersion">
                <CardHeader class="space-y-1">
                  <div class="flex flex-wrap items-center justify-between gap-2">
                    <CardTitle class="flex items-center gap-2 text-base">
                      <span>{{ activeVersion.label }}</span>
                      <Badge v-if="activeVersion.edition" variant="outline">
                        {{ activeVersion.edition }}
                      </Badge>
                      <Badge
                        :variant="activeVersion.monitored ? 'secondary' : 'outline'"
                        class="text-[10px]"
                        :class="activeVersion.monitored ? 'bg-emerald-500/15 text-emerald-400' : 'text-muted-foreground'"
                      >
                        {{ activeVersion.monitored ? 'Monitored' : 'Unmonitored' }}
                      </Badge>
                    </CardTitle>
                    <span class="text-xs text-muted-foreground">
                      {{ activeVersion.files.length }} {{ activeVersion.files.length === 1 ? 'file' : 'files' }}
                    </span>
                  </div>
                  <CardDescription class="font-mono text-xs break-all">
                    {{ activeVersion.folder_path }}
                  </CardDescription>
                </CardHeader>

                <CardContent class="divide-y text-xs">
                  <div v-for="f in activeVersion.files" :key="f.id" class="space-y-2 py-3 first:pt-0 last:pb-0">
                    <div class="flex items-start justify-between gap-3">
                      <div class="flex items-start gap-2 font-mono">
                        <FileVideo class="mt-0.5 size-3.5 shrink-0 text-muted-foreground" />
                        <span class="break-all">{{ f.relative_path }}</span>
                      </div>
                      <span class="shrink-0 font-medium text-muted-foreground">
                        {{ formatSize(f.size_bytes) }}
                      </span>
                    </div>
                    <div class="flex flex-wrap gap-1.5 pl-5">
                      <Badge v-if="f.resolution" variant="secondary">{{ f.resolution }}</Badge>
                      <Badge v-if="f.quality_source" variant="outline">{{ f.quality_source }}</Badge>
                      <Badge v-if="f.hdr_format" variant="success">{{ f.hdr_format }}</Badge>
                      <Badge v-if="f.video_codec" variant="outline">{{ f.video_codec }}</Badge>
                      <Badge v-if="f.audio_codec" variant="outline">
                        {{ f.audio_codec }} {{ f.audio_channels ?? '' }}
                      </Badge>
                      <Badge v-if="f.release_group" variant="secondary">-{{ f.release_group }}</Badge>
                    </div>
                  </div>

                  <p v-if="activeVersion.files.length === 0" class="py-4 text-muted-foreground">
                    No media files on disk yet for this version target.
                  </p>
                </CardContent>
              </Card>
            </section>

            <!-- Seasons & Episodes (TV / Anime) -->
            <section v-if="item.seasons.length > 0" class="space-y-3">
              <h2 class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
                Seasons &amp; Episodes
              </h2>
              <Card v-for="s in item.seasons" :key="s.id">
                <CardHeader>
                  <div class="flex items-center justify-between">
                    <CardTitle class="text-base">
                      {{ s.name || (s.season_number === 0 ? 'Specials' : `Season ${s.season_number}`) }}
                    </CardTitle>
                    <Badge variant="secondary" class="text-xs">
                      {{ s.episodes.filter((e) => e.has_file).length }} / {{ s.episodes.length }} On Disk
                    </Badge>
                  </div>
                </CardHeader>
                <CardContent class="divide-y text-xs">
                  <div
                    v-for="ep in s.episodes"
                    :key="ep.id"
                    class="flex items-center justify-between gap-3 py-2"
                  >
                    <div class="min-w-0">
                      <span class="font-mono text-muted-foreground">
                        S{{ pad2(ep.season_number) }}E{{ pad2(ep.episode_number) }}
                      </span>
                      <span class="ml-2 font-medium">{{ ep.title || `Episode ${ep.episode_number}` }}</span>
                      <span v-if="ep.air_date" class="ml-2 text-muted-foreground">{{ ep.air_date }}</span>
                    </div>
                    <Badge :variant="ep.has_file ? 'success' : 'outline'" class="shrink-0 text-[10px]">
                      {{ ep.has_file ? 'On Disk' : 'Missing' }}
                    </Badge>
                  </div>
                </CardContent>
              </Card>
            </section>
          </div>

          <!-- Right Metadata Rail -->
          <aside class="space-y-4">
            <Card>
              <CardHeader class="pb-3">
                <CardTitle class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
                  Media Info
                </CardTitle>
              </CardHeader>
              <CardContent class="space-y-2.5 text-xs">
                <div class="flex items-center justify-between">
                  <span class="text-muted-foreground">Status</span>
                  <span class="font-medium">{{ formatStatus(item.status) }}</span>
                </div>
                <div v-if="item.runtime_mins" class="flex items-center justify-between">
                  <span class="text-muted-foreground">Runtime</span>
                  <span>{{ item.runtime_mins }} min</span>
                </div>
                <div v-if="item.content_rating" class="flex items-center justify-between">
                  <span class="text-muted-foreground">Rating</span>
                  <span>{{ item.content_rating }}</span>
                </div>
                <div class="flex items-center justify-between">
                  <span class="text-muted-foreground">Versions</span>
                  <span class="font-medium">{{ item.versions.length }}</span>
                </div>
                <div class="flex items-center justify-between">
                  <span class="text-muted-foreground">Monitoring</span>
                  <span :class="isAnyMonitored ? 'font-medium text-emerald-400' : 'text-muted-foreground'">
                    {{ isAnyMonitored ? 'Monitored' : 'Unmonitored' }}
                  </span>
                </div>
                <div class="flex items-center justify-between border-t pt-2.5">
                  <span class="inline-flex items-center gap-1.5 text-muted-foreground">
                    <HardDrive class="size-3.5" />
                    Total Disk
                  </span>
                  <span class="font-mono font-medium">{{ formatSize(totalBytes) }}</span>
                </div>
              </CardContent>
            </Card>
          </aside>
        </div>
      </template>
    </div>
  </AppShell>
</template>

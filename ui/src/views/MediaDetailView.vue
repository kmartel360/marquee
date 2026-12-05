<script setup lang="ts">
import { ArrowLeft, Check, FileVideo, Layers, Search, Wrench } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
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
  label: string
  folder_path: string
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

const route = useRoute()
const item = ref<MediaItemDetail | null>(null)
const error = ref<string | null>(null)

// Fix Match state
const showFixMatch = ref(false)
const matchQuery = ref('')
const matchResults = ref<TmdbResult[]>([])
const matching = ref(false)

function formatSize(bytes: number): string {
  if (bytes <= 0) return '0 B'
  const gb = bytes / (1024 * 1024 * 1024)
  if (gb >= 1) return `${gb.toFixed(2)} GB`
  const mb = bytes / (1024 * 1024)
  return `${mb.toFixed(1)} MB`
}

function pad2(n: number): string {
  return String(n).padStart(2, '0')
}

async function load() {
  error.value = null
  try {
    item.value = await apiFetch<MediaItemDetail>(`/api/v1/library/items/${route.params.id}`)
    matchQuery.value = item.value.title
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

onMounted(load)
</script>

<template>
  <AppShell :title="item?.title ?? 'Media Details'">
    <div class="mx-auto max-w-5xl space-y-6">
      <div class="flex items-center justify-between">
        <RouterLink to="/">
          <Button size="sm" variant="ghost">
            <ArrowLeft class="size-4" />
            Back to Library
          </Button>
        </RouterLink>
        <Button v-if="item" size="sm" variant="outline" @click="showFixMatch = !showFixMatch">
          <Wrench class="size-3.5" />
          Fix Match
        </Button>
      </div>

      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
      >
        {{ error }}
      </div>

      <!-- Fix Match Drawer -->
      <Card v-if="showFixMatch && item">
        <CardHeader>
          <CardTitle class="text-base">Fix TMDB Match</CardTitle>
          <CardDescription>Search TMDB to re-link this title and refresh metadata/episodes.</CardDescription>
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

      <div v-if="item" class="grid gap-6 md:grid-cols-[200px_1fr]">
        <div class="overflow-hidden rounded-xl border bg-muted aspect-[2/3]">
          <img
            v-if="item.poster_url"
            :src="item.poster_url"
            :alt="item.title"
            class="h-full w-full object-cover"
          />
        </div>

        <div class="space-y-4">
          <div>
            <div class="flex flex-wrap items-center gap-2">
              <h1 class="text-2xl font-semibold tracking-tight">{{ item.title }}</h1>
              <span v-if="item.year" class="text-lg text-muted-foreground">({{ item.year }})</span>
              <Badge variant="secondary" class="uppercase">{{ item.media_type }}</Badge>
              <Badge v-if="item.content_rating" variant="outline">{{ item.content_rating }}</Badge>
              <Badge v-if="item.runtime_mins" variant="outline">{{ item.runtime_mins }} min</Badge>
              <Badge v-if="item.tmdb_id" variant="outline" class="font-mono text-xs">
                TMDB #{{ item.tmdb_id }}
              </Badge>
              <Badge v-if="item.imdb_id" variant="outline" class="font-mono text-xs">
                {{ item.imdb_id }}
              </Badge>
            </div>
            <div v-if="item.genres.length > 0" class="mt-2 flex flex-wrap gap-1.5">
              <Badge v-for="g in item.genres" :key="g" variant="secondary" class="text-[11px]">
                {{ g }}
              </Badge>
            </div>
            <p v-if="item.overview" class="mt-3 text-sm leading-relaxed text-muted-foreground">
              {{ item.overview }}
            </p>
          </div>

          <!-- Seasons & Episodes (TV / Anime) -->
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

          <!-- Version Targets & Discovered Files -->
          <Card v-for="v in item.versions" :key="v.id">
            <CardHeader>
              <CardTitle class="flex items-center gap-2 text-base">
                <Layers class="size-4" />
                Version Target: {{ v.label }}
                <Badge v-if="v.edition" variant="outline">{{ v.edition }}</Badge>
              </CardTitle>
              <CardDescription class="font-mono text-xs">{{ v.folder_path }}</CardDescription>
            </CardHeader>
            <CardContent class="divide-y text-xs">
              <div v-for="f in v.files" :key="f.id" class="space-y-1.5 py-2.5">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex items-center gap-2 font-mono">
                    <FileVideo class="size-3.5 shrink-0 text-muted-foreground" />
                    <span class="break-all">{{ f.relative_path }}</span>
                  </div>
                  <span class="shrink-0 text-muted-foreground">{{ formatSize(f.size_bytes) }}</span>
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
              <p v-if="v.files.length === 0" class="py-3 text-muted-foreground">
                No media files on disk yet for this version target.
              </p>
            </CardContent>
          </Card>
        </div>
      </div>
    </div>
  </AppShell>
</template>

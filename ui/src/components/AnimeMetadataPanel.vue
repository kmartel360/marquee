<script setup lang="ts">
import { Award, ExternalLink, Layers, Link2, RefreshCw, Sparkles } from 'lucide-vue-next'
import { computed, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { RouterLink } from 'vue-router'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'

interface TmdbEpisodeGroupSummary {
  id: string
  name: string
  description: string | null
  group_type: number
  group_type_label: string
  episode_count: number
  group_count: number
}

interface SeaDexRelease {
  id: string
  release_group: string
  info_hash: string | null
  url: string | null
  is_best: boolean
  dual_audio: boolean
  tracker: string | null
}

interface SeaDexEntry {
  anilist_id: number
  notes: string | null
  releases: SeaDexRelease[]
}

interface AnimeRelationView {
  relation_type: string
  anilist_id: number
  title: string
  format: string | null
  local_media_item_id: string | null
}

interface AnimeEnrichSummary {
  media_item_id: string
  anilist_id: number | null
  anidb_id: number | null
  mal_id: number | null
  tvdb_id: number | null
  aliases_count: number
  xem_episodes_mapped: number
}

const props = defineProps<{
  mediaItemId: string
  tmdbId: number | null
  anilistId: number | null
  anidbId: number | null
  malId: number | null
  episodeOrdering: string
  tmdbEpisodeGroupId: string | null
  aliases: string[]
  canManage: boolean
}>()

const emit = defineEmits<{
  updated: []
}>()

const { t } = useI18n()

const enriching = ref(false)
const savingOrdering = ref(false)
const loadingExtras = ref(false)
const notice = ref<string | null>(null)
const error = ref<string | null>(null)

const episodeGroups = ref<TmdbEpisodeGroupSummary[]>([])
const seadex = ref<SeaDexEntry | null>(null)
const relations = ref<AnimeRelationView[]>([])

const selectedOrdering = ref(props.episodeOrdering || 'tmdb_aired')
const selectedGroupId = ref(props.tmdbEpisodeGroupId || '')

watch(
  () => [props.episodeOrdering, props.tmdbEpisodeGroupId],
  ([ord, grp]) => {
    selectedOrdering.value = ord || 'tmdb_aired'
    selectedGroupId.value = grp || ''
  },
)

const relationGroups = computed(() =>
  relations.value.filter((r) =>
    ['PREQUEL', 'SEQUEL', 'SIDE_STORY', 'PARENT', 'ALTERNATIVE'].includes(r.relation_type),
  ),
)

function formatRelationType(raw: string): string {
  const key = `animeMetadata.relations.${raw}`
  const translated = t(key)
  if (translated !== key) return translated
  return raw
    .toLowerCase()
    .split('_')
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
    .join(' ')
}

async function loadExtras() {
  loadingExtras.value = true
  try {
    const tasks: Promise<void>[] = []
    if (props.tmdbId) {
      tasks.push(
        apiFetch<TmdbEpisodeGroupSummary[]>(
          `/api/v1/library/items/${props.mediaItemId}/episode-groups`,
        )
          .then((g) => {
            episodeGroups.value = g
          })
          .catch(() => {
            episodeGroups.value = []
          }),
      )
    }
    if (props.anilistId) {
      tasks.push(
        apiFetch<SeaDexEntry | null>(`/api/v1/library/items/${props.mediaItemId}/seadex`)
          .then((s) => {
            seadex.value = s
          })
          .catch(() => {
            seadex.value = null
          }),
      )
      tasks.push(
        apiFetch<AnimeRelationView[]>(
          `/api/v1/library/items/${props.mediaItemId}/anime-relations`,
        )
          .then((r) => {
            relations.value = r
          })
          .catch(() => {
            relations.value = []
          }),
      )
    }
    await Promise.all(tasks)
  } finally {
    loadingExtras.value = false
  }
}

async function enrichAnime() {
  enriching.value = true
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<AnimeEnrichSummary>(
      `/api/v1/library/items/${props.mediaItemId}/anime-enrich`,
      { method: 'POST', body: JSON.stringify({}) },
    )
    notice.value = t('animeMetadata.enrichedNotice', {
      aliases: res.aliases_count,
      mapped: res.xem_episodes_mapped,
    })
    emit('updated')
    await loadExtras()
  } catch (err) {
    error.value = formatApiError(err, t('animeMetadata.enrichFailed'))
  } finally {
    enriching.value = false
  }
}

async function applyEpisodeOrdering() {
  savingOrdering.value = true
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/library/items/${props.mediaItemId}/episode-ordering`, {
      method: 'POST',
      body: JSON.stringify({
        episode_ordering: selectedOrdering.value,
        tmdb_episode_group_id:
          selectedOrdering.value === 'tmdb_episode_group' ? selectedGroupId.value : null,
      }),
    })
    notice.value = t('animeMetadata.orderingUpdated')
    emit('updated')
  } catch (err) {
    error.value = formatApiError(err, t('animeMetadata.orderingFailed'))
  } finally {
    savingOrdering.value = false
  }
}

onMounted(loadExtras)
watch(() => [props.mediaItemId, props.anilistId], loadExtras)
</script>

<template>
  <Card>
    <CardHeader
      class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0"
    >
      <div class="min-w-0 space-y-1">
        <CardTitle class="flex flex-wrap items-center gap-2 text-base">
          <Sparkles class="size-4" />
          {{ t('animeMetadata.title') }}
        </CardTitle>
        <CardDescription>
          {{ t('animeMetadata.description') }}
        </CardDescription>
      </div>
      <div v-if="canManage" class="flex flex-wrap items-center gap-2 shrink-0">
        <Button
          type="button"
          size="sm"
          variant="outline"
          class="h-10 sm:h-8"
          :disabled="enriching"
          @click="enrichAnime"
        >
          <RefreshCw class="size-3.5" :class="{ 'animate-spin': enriching }" />
          {{ enriching ? t('animeMetadata.enriching') : t('animeMetadata.enrichAnime') }}
        </Button>
      </div>
    </CardHeader>

    <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
      <div
        v-if="error"
        role="alert"
        class="rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive"
      >
        {{ error }}
      </div>
      <div
        v-if="notice"
        role="status"
        class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-700 dark:text-emerald-400"
      >
        {{ notice }}
      </div>

      <!-- Cross-Database IDs & Aliases -->
      <div class="flex flex-wrap items-center gap-2 text-xs">
        <a
          v-if="anilistId"
          :href="`https://anilist.co/anime/${anilistId}`"
          target="_blank"
          rel="noopener noreferrer"
          class="inline-flex items-center gap-1 rounded-md border px-2 py-1 text-sky-700 hover:bg-muted dark:text-sky-400"
        >
          {{ t('animeMetadata.anilistId', { id: anilistId }) }}
          <ExternalLink class="size-3" />
        </a>
        <a
          v-if="anidbId"
          :href="`https://anidb.net/anime/${anidbId}`"
          target="_blank"
          rel="noopener noreferrer"
          class="inline-flex items-center gap-1 rounded-md border px-2 py-1 text-foreground hover:bg-muted"
        >
          {{ t('animeMetadata.anidbId', { id: anidbId }) }}
          <ExternalLink class="size-3" />
        </a>
        <a
          v-if="malId"
          :href="`https://myanimelist.net/anime/${malId}`"
          target="_blank"
          rel="noopener noreferrer"
          class="inline-flex items-center gap-1 rounded-md border px-2 py-1 text-foreground hover:bg-muted"
        >
          {{ t('animeMetadata.malId', { id: malId }) }}
          <ExternalLink class="size-3" />
        </a>
        <span v-if="!anilistId && !anidbId && !malId" class="text-muted-foreground">
          {{ t('animeMetadata.noIdsPrefix') }} <strong>{{ t('animeMetadata.enrichAnime') }}</strong>
          {{ t('animeMetadata.noIdsSuffix') }}
        </span>
      </div>

      <div v-if="aliases.length > 0" class="flex flex-wrap gap-1.5">
        <Badge
          v-for="alias in aliases.slice(0, 6)"
          :key="alias"
          variant="secondary"
          class="max-w-full truncate text-[11px]"
        >
          {{ alias }}
        </Badge>
      </div>

      <!-- Episode Ordering Selector -->
      <div v-if="canManage" class="grid grid-cols-1 gap-3 border-t pt-4 sm:grid-cols-2">
        <div class="min-w-0 space-y-1.5">
          <Label for="anime-episode-ordering" class="flex items-center gap-1.5 text-xs">
            <Layers class="size-3.5" />
            {{ t('animeMetadata.episodeOrderingLabel') }}
          </Label>
          <select
            id="anime-episode-ordering"
            v-model="selectedOrdering"
            class="flex h-10 w-full rounded-md border border-input bg-background px-2.5 text-base sm:h-9 sm:text-sm"
          >
            <option value="tmdb_aired">{{ t('animeMetadata.orderingTmdbAired') }}</option>
            <option value="absolute">{{ t('animeMetadata.orderingAbsolute') }}</option>
            <option value="tmdb_episode_group" :disabled="episodeGroups.length === 0">
              {{ t('animeMetadata.orderingTmdbGroup', { count: episodeGroups.length }) }}
            </option>
            <option value="tvdb_aired">{{ t('animeMetadata.orderingTvdbAired') }}</option>
          </select>
        </div>

        <div
          v-if="selectedOrdering === 'tmdb_episode_group' && episodeGroups.length > 0"
          class="min-w-0 space-y-1.5"
        >
          <Label for="anime-episode-group" class="text-xs">
            {{ t('animeMetadata.tmdbEpisodeGroupLabel') }}
          </Label>
          <select
            id="anime-episode-group"
            v-model="selectedGroupId"
            class="flex h-10 w-full rounded-md border border-input bg-background px-2.5 text-base sm:h-9 sm:text-sm"
          >
            <option value="" disabled>{{ t('animeMetadata.selectEpisodeGroup') }}</option>
            <option v-for="g in episodeGroups" :key="g.id" :value="g.id">
              {{
                t('animeMetadata.episodeGroupOption', {
                  name: g.name,
                  type: g.group_type_label,
                  count: g.episode_count,
                })
              }}
            </option>
          </select>
        </div>

        <div class="flex items-end sm:col-span-2">
          <Button
            type="button"
            size="sm"
            class="h-10 sm:h-8"
            :disabled="
              savingOrdering ||
              (selectedOrdering === 'tmdb_episode_group' && !selectedGroupId)
            "
            @click="applyEpisodeOrdering"
          >
            {{ savingOrdering ? t('animeMetadata.applying') : t('animeMetadata.applyOrdering') }}
          </Button>
        </div>
      </div>

      <!-- SeaDex Curated Release Picks -->
      <div v-if="seadex && seadex.releases.length > 0" class="space-y-2 border-t pt-4">
        <div class="flex items-center gap-1.5 text-xs font-medium">
          <Award class="size-3.5 text-amber-600 dark:text-amber-400" />
          {{ t('animeMetadata.seadexTitle') }}
        </div>
        <div class="flex flex-wrap gap-2">
          <div
            v-for="rel in seadex.releases.slice(0, 6)"
            :key="rel.id || rel.release_group"
            class="flex flex-wrap items-center gap-1.5 rounded-md border bg-muted/30 px-2.5 py-1.5 text-xs"
          >
            <Badge
              :variant="rel.is_best ? 'success' : 'secondary'"
              class="px-1.5 py-0 text-[10px]"
            >
              {{ rel.is_best ? t('animeMetadata.seadexBest') : t('animeMetadata.seadexAlt') }}
            </Badge>
            <span class="font-medium">{{ rel.release_group }}</span>
            <Badge v-if="rel.dual_audio" variant="outline" class="px-1.5 py-0 text-[10px]">
              {{ t('animeMetadata.dualAudio') }}
            </Badge>
          </div>
        </div>
        <p v-if="seadex.notes" class="text-xs text-muted-foreground break-words">
          {{ seadex.notes }}
        </p>
      </div>

      <!-- Franchise / Watch-Order Relations (AniList) -->
      <div v-if="relationGroups.length > 0" class="space-y-2 border-t pt-4">
        <div class="flex items-center gap-1.5 text-xs font-medium">
          <Link2 class="size-3.5" />
          {{ t('animeMetadata.franchiseTitle') }}
        </div>
        <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
          <div
            v-for="rel in relationGroups.slice(0, 6)"
            :key="`${rel.relation_type}-${rel.anilist_id}`"
            class="flex min-w-0 items-center justify-between gap-2 rounded-md border px-3 py-2 text-xs"
          >
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-1.5">
                <Badge variant="outline" class="px-1.5 py-0 text-[10px]">
                  {{ formatRelationType(rel.relation_type) }}
                </Badge>
                <span v-if="rel.format" class="text-[10px] text-muted-foreground">
                  {{ rel.format }}
                </span>
              </div>
              <p class="mt-1 truncate font-medium">{{ rel.title }}</p>
            </div>
            <RouterLink
              v-if="rel.local_media_item_id"
              :to="`/media/${rel.local_media_item_id}`"
              class="shrink-0 text-primary underline-offset-4 hover:underline"
            >
              {{ t('animeMetadata.open') }}
            </RouterLink>
            <a
              v-else
              :href="`https://anilist.co/anime/${rel.anilist_id}`"
              target="_blank"
              rel="noopener noreferrer"
              class="inline-flex shrink-0 items-center gap-1 text-muted-foreground hover:text-foreground"
            >
              {{ t('animeMetadata.anilist') }}
              <ExternalLink class="size-3" />
            </a>
          </div>
        </div>
      </div>
    </CardContent>
  </Card>
</template>

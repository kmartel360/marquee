<script setup lang="ts">
import {
  ArrowRight,
  Ban,
  CircleCheck,
  FileCodeCorner,
  FolderSync,
  HardDrive,
  Plus,
  Save,
  ShieldAlert,
  Sparkles,
  Trash2,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import FolderBrowser from '@/components/FolderBrowser.vue'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'
import { formatDate } from '@/lib/format'
import { useAuthStore } from '@/stores/auth'

const { t, locale } = useI18n()

interface MediaManagementConfig {
  rename_movies: boolean
  rename_episodes: boolean
  replace_illegal_characters: boolean
  colon_replacement: 'delete' | 'dash' | 'space_dash' | 'space_dash_space' | 'smart'
  multi_episode_style: 'extend' | 'duplicate' | 'repeat' | 'scene' | 'range' | 'prefixed_range'
  movie_folder_format: string
  movie_file_format: string
  series_folder_format: string
  season_folder_format: string
  specials_folder_format: string
  standard_episode_format: string
  daily_episode_format: string
  anime_episode_format: string
  use_hardlinks: boolean
  import_extra_files: boolean
  extra_file_extensions: string[]
  recycle_bin_path: string | null
  recycle_bin_cleanup_days: number
  use_ffprobe: boolean
  set_permissions: boolean
  chmod_folder: string
  chmod_file: string
  create_empty_folders: boolean
  delete_empty_folders: boolean
  minimum_free_space_mb: number
  unmonitor_deleted_media: boolean
  read_only_mode: boolean
}

interface NamingPreviewSet {
  movie_folder: string
  movie_file: string
  series_folder: string
  season_folder: string
  specials_folder: string
  standard_episode: string
  multi_episode: string
  daily_episode: string
  anime_episode: string
}

interface TokenDoc {
  token: string
  category: string
  description: string
  example: string
}

interface SettingsPayload {
  config: MediaManagementConfig
  previews: NamingPreviewSet
  ffprobe_available: boolean
  read_only_env_locked?: boolean
  tokens: TokenDoc[]
  presets: {
    trash: MediaManagementConfig
    plex: MediaManagementConfig
    jellyfin: MediaManagementConfig
  }
}

interface LibraryOption {
  id: string
  name: string
  media_type: string
}

interface OrganizePlan {
  media_file_id: string
  media_title: string
  current_relative_path: string
  target_relative_path: string
  status: string
  reason: string | null
  disambiguated?: boolean
  sidecars: { current_path: string; target_path: string }[]
}

interface OrganizePreview {
  total_files: number
  changes_count: number
  conflicts_count: number
  missing_count: number
  warnings?: string[]
  items: OrganizePlan[]
}

interface ImportExclusionItem {
  id: string
  media_type: string
  tmdb_id: number
  title: string
  year: number | null
  created_at: string
}

const config = ref<MediaManagementConfig | null>(null)
const previews = ref<NamingPreviewSet | null>(null)
const tokens = ref<TokenDoc[]>([])
const presets = ref<SettingsPayload['presets'] | null>(null)
const ffprobeAvailable = ref(false)
const readOnlyEnvLocked = ref(false)
const extraExtsText = ref('')
const recyclePath = ref('')
const showRecycleBrowser = ref(false)
const showTokens = ref(false)
const saving = ref(false)
const notice = ref<string | null>(null)
const error = ref<string | null>(null)
const savedSnapshot = ref('')

type TemplateFieldKey =
  | 'movie_folder_format'
  | 'movie_file_format'
  | 'series_folder_format'
  | 'season_folder_format'
  | 'specials_folder_format'
  | 'standard_episode_format'
  | 'daily_episode_format'
  | 'anime_episode_format'

const activeTemplateField = ref<TemplateFieldKey>('movie_file_format')

const auth = useAuthStore()
const canManageLibrary = computed(() => auth.hasPermission('library.manage'))

// Bulk organize state
const libraries = ref<LibraryOption[]>([])
const selectedLibraryId = ref('')
const organizePreview = ref<OrganizePreview | null>(null)
const previewingOrganize = ref(false)
const applyingOrganize = ref(false)
const confirmOrganizeOpen = ref(false)
const organizeModalError = ref<string | null>(null)

// Import exclusions state
const exclusions = ref<ImportExclusionItem[]>([])
const exclusionSearch = ref('')
const newExclType = ref<'movies' | 'tv' | 'anime'>('movies')
const newExclTmdbId = ref('')
const newExclTitle = ref('')
const newExclYear = ref('')
const addingExclusion = ref(false)
const deletingExclusionId = ref<string | null>(null)
const confirmExclusion = ref<ImportExclusionItem | null>(null)
const exclusionModalError = ref<string | null>(null)

let previewTimer: ReturnType<typeof setTimeout> | null = null

// Clear stale preview whenever the selected library changes so Apply can never rename an unpreviewed library.
watch(selectedLibraryId, () => {
  organizePreview.value = null
  confirmOrganizeOpen.value = false
  organizeModalError.value = null
})

const isDirty = computed(() => {
  const payload = buildPayload()
  if (!payload || !savedSnapshot.value) return false
  return JSON.stringify(payload) !== savedSnapshot.value
})

const filteredExclusions = computed(() => {
  const q = exclusionSearch.value.trim().toLowerCase()
  if (!q) return exclusions.value
  return exclusions.value.filter(
    (e) =>
      e.title.toLowerCase().includes(q) ||
      String(e.tmdb_id).includes(q) ||
      e.media_type.toLowerCase().includes(q),
  )
})

function insertToken(token: string) {
  if (!config.value) return
  const key = activeTemplateField.value
  const current = config.value[key] ?? ''
  const sep = current.length > 0 && !current.endsWith(' ') && !current.endsWith('[') && !current.endsWith('-') ? ' ' : ''
  config.value[key] = `${current}${sep}${token}`
}

const changedPlans = computed(() =>
  (organizePreview.value?.items ?? []).filter((i) => i.status !== 'unchanged'),
)

const movieMultiVersionHint = computed(() => {
  const fmt = config.value?.movie_file_format?.toLowerCase() ?? ''
  if (!fmt.trim()) return null
  const hasQuality = fmt.includes('{quality') || fmt.includes('{mediainfo')
  const hasEdition = fmt.includes('{edition')
  if (hasQuality && hasEdition) return null
  const missing: string[] = []
  if (!hasQuality) missing.push('{Quality Full}')
  if (!hasEdition) missing.push('{edition-{Edition}}')
  return t('settingsMediaManagement.multiVersionHint', {
    missing: missing.join(t('settingsMediaManagement.multiVersionAnd')),
  })
})

async function load() {
  error.value = null
  try {
    const [data, libs, excls] = await Promise.all([
      apiFetch<SettingsPayload>('/api/v1/media-management/settings'),
      apiFetch<LibraryOption[]>('/api/v1/libraries'),
      apiFetch<ImportExclusionItem[]>('/api/v1/media-management/exclusions').catch(() => []),
    ])
    config.value = data.config
    previews.value = data.previews
    tokens.value = data.tokens
    presets.value = data.presets
    ffprobeAvailable.value = data.ffprobe_available
    readOnlyEnvLocked.value = Boolean(data.read_only_env_locked)
    extraExtsText.value = data.config.extra_file_extensions.join(', ')
    recyclePath.value = data.config.recycle_bin_path ?? ''
    auth.setSafetyState({
      readOnlyMode: Boolean(data.read_only_env_locked || data.config.read_only_mode),
      readOnlyEnvLocked: Boolean(data.read_only_env_locked),
      recycleBinConfigured: Boolean(data.config.recycle_bin_path?.trim()),
    })
    savedSnapshot.value = JSON.stringify(buildPayload())
    libraries.value = libs
    exclusions.value = excls
    if (libs.length > 0 && !selectedLibraryId.value) {
      selectedLibraryId.value = libs[0].id
    }
  } catch (err) {
    error.value = formatApiError(err, t('settingsMediaManagement.loadFailed'))
  }
}

async function addExclusion() {
  if (addingExclusion.value || !canManageLibrary.value) return
  const tmdbId = Number.parseInt(newExclTmdbId.value.trim(), 10)
  const title = newExclTitle.value.trim()
  if (!Number.isFinite(tmdbId) || tmdbId <= 0) {
    error.value = t('settingsMediaManagement.validTmdbIdRequired')
    return
  }
  if (!title) {
    error.value = t('settingsMediaManagement.exclusionTitleRequired')
    return
  }
  const yearNum = newExclYear.value.trim() ? Number.parseInt(newExclYear.value.trim(), 10) : null
  addingExclusion.value = true
  error.value = null
  notice.value = null
  try {
    await apiFetch<ImportExclusionItem>('/api/v1/media-management/exclusions', {
      method: 'POST',
      body: JSON.stringify({
        media_type: newExclType.value,
        tmdb_id: tmdbId,
        title,
        year: yearNum && Number.isFinite(yearNum) ? yearNum : null,
      }),
    })
    newExclTmdbId.value = ''
    newExclTitle.value = ''
    newExclYear.value = ''
    exclusions.value = await apiFetch<ImportExclusionItem[]>('/api/v1/media-management/exclusions')
    notice.value = t('settingsMediaManagement.exclusionAdded', { title, tmdbId })
  } catch (err) {
    error.value = formatApiError(err, t('settingsMediaManagement.exclusionAddFailed'))
  } finally {
    addingExclusion.value = false
  }
}

async function removeExclusion(excl: ImportExclusionItem) {
  if (deletingExclusionId.value || !canManageLibrary.value) return
  deletingExclusionId.value = excl.id
  exclusionModalError.value = null
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/media-management/exclusions/${encodeURIComponent(excl.id)}`, {
      method: 'DELETE',
    })
    exclusions.value = exclusions.value.filter((e) => e.id !== excl.id)
    confirmExclusion.value = null
    notice.value = t('settingsMediaManagement.exclusionRemoved', { title: excl.title })
  } catch (err) {
    exclusionModalError.value = formatApiError(err, t('settingsMediaManagement.exclusionRemoveFailed'))
  } finally {
    deletingExclusionId.value = null
  }
}

function buildPayload(): MediaManagementConfig | null {
  if (!config.value) return null
  return {
    ...config.value,
    extra_file_extensions: extraExtsText.value
      .split(',')
      .map((s) => s.trim().replace(/^\./, '').toLowerCase())
      .filter(Boolean),
    recycle_bin_path: recyclePath.value.trim() || null,
  }
}

watch(
  config,
  () => {
    if (!config.value) return
    if (previewTimer) clearTimeout(previewTimer)
    previewTimer = setTimeout(async () => {
      const payload = buildPayload()
      if (!payload) return
      try {
        previews.value = await apiFetch<NamingPreviewSet>('/api/v1/media-management/preview', {
          method: 'POST',
          body: JSON.stringify(payload),
        })
      } catch {
        // Ignore transient preview errors while typing
      }
    }, 220)
  },
  { deep: true },
)

function applyPreset(name: 'trash' | 'plex' | 'jellyfin') {
  if (!presets.value || !config.value) return
  const p = presets.value[name]
  config.value = {
    ...config.value,
    colon_replacement: p.colon_replacement,
    multi_episode_style: p.multi_episode_style,
    movie_folder_format: p.movie_folder_format,
    movie_file_format: p.movie_file_format,
    series_folder_format: p.series_folder_format,
    season_folder_format: p.season_folder_format,
    specials_folder_format: p.specials_folder_format,
    standard_episode_format: p.standard_episode_format,
    daily_episode_format: p.daily_episode_format,
    anime_episode_format: p.anime_episode_format,
  }
  notice.value = t('settingsMediaManagement.presetApplied', { name: name.toUpperCase() })
}

async function save() {
  if (saving.value) return
  const payload = buildPayload()
  if (!payload) return
  saving.value = true
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<SettingsPayload>('/api/v1/media-management/settings', {
      method: 'PUT',
      body: JSON.stringify(payload),
    })
    config.value = res.config
    previews.value = res.previews
    extraExtsText.value = res.config.extra_file_extensions.join(', ')
    recyclePath.value = res.config.recycle_bin_path ?? ''
    readOnlyEnvLocked.value = Boolean(res.read_only_env_locked)
    auth.setSafetyState({
      readOnlyMode: Boolean(res.read_only_env_locked || res.config.read_only_mode),
      readOnlyEnvLocked: Boolean(res.read_only_env_locked),
      recycleBinConfigured: Boolean(res.config.recycle_bin_path?.trim()),
    })
    savedSnapshot.value = JSON.stringify(buildPayload())
    notice.value = t('settingsMediaManagement.savedNotice')
  } catch (err) {
    error.value = formatApiError(err, t('settingsMediaManagement.saveFailed'))
  } finally {
    saving.value = false
  }
}

async function runOrganizePreview(preserveBanner = false) {
  if (!selectedLibraryId.value || previewingOrganize.value || applyingOrganize.value || !canManageLibrary.value) return
  previewingOrganize.value = true
  if (!preserveBanner) {
    error.value = null
    notice.value = null
  }
  try {
    organizePreview.value = await apiFetch<OrganizePreview>(
      '/api/v1/media-management/organize/preview',
      {
        method: 'POST',
        body: JSON.stringify({ library_id: selectedLibraryId.value }),
      },
    )
  } catch (err) {
    error.value = formatApiError(err, t('settingsMediaManagement.previewOrganizeFailed'))
  } finally {
    previewingOrganize.value = false
  }
}

async function applyOrganize() {
  if (!selectedLibraryId.value || applyingOrganize.value || !canManageLibrary.value) return
  applyingOrganize.value = true
  organizeModalError.value = null
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{
      renamed: number
      sidecars_moved: number
      skipped: number
      failed: number
      errors: string[]
    }>('/api/v1/media-management/organize/apply', {
      method: 'POST',
      body: JSON.stringify({ library_id: selectedLibraryId.value }),
    })
    confirmOrganizeOpen.value = false
    const failedSuffix =
      res.failed > 0 ? t('settingsMediaManagement.organizedFailedSuffix', { failed: res.failed }) : ''
    notice.value = t('settingsMediaManagement.organizedNotice', {
      renamed: res.renamed,
      sidecars: res.sidecars_moved,
      failedSuffix,
    })
    if (res.errors.length > 0) {
      error.value = res.errors.join(' · ')
    }
    applyingOrganize.value = false
    await runOrganizePreview(true)
  } catch (err) {
    organizeModalError.value = formatApiError(err, t('settingsMediaManagement.organizeFailed'))
  } finally {
    applyingOrganize.value = false
  }
}

const activeTab = ref<'naming' | 'handling' | 'organize' | 'exclusions'>('naming')
const tabs = computed<PageTabItem<'naming' | 'handling' | 'organize' | 'exclusions'>[]>(() => [
  { id: 'naming', label: t('settingsMediaManagement.tabNaming'), icon: FileCodeCorner },
  { id: 'handling', label: t('settingsMediaManagement.tabHandling'), icon: HardDrive },
  { id: 'organize', label: t('settingsMediaManagement.tabOrganize'), icon: FolderSync },
  { id: 'exclusions', label: t('settingsMediaManagement.tabExclusions'), icon: Ban, count: exclusions.value.length },
])

watch(activeTab, () => {
  error.value = null
  notice.value = null
})

function onGlobalKeydown(e: KeyboardEvent) {
  if (e.key !== 'Escape') return
  if (confirmOrganizeOpen.value && !applyingOrganize.value) {
    confirmOrganizeOpen.value = false
    organizeModalError.value = null
  } else if (confirmExclusion.value && !deletingExclusionId.value) {
    confirmExclusion.value = null
    exclusionModalError.value = null
  }
}

onMounted(() => {
  load()
  window.addEventListener('keydown', onGlobalKeydown)
})

onBeforeUnmount(() => {
  if (previewTimer) clearTimeout(previewTimer)
  window.removeEventListener('keydown', onGlobalKeydown)
})
</script>

<template>
  <div class="space-y-6">
    <div
      v-if="notice"
      class="flex items-center gap-2 rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-300"
    >
      <CircleCheck class="size-4 shrink-0" />
      {{ notice }}
    </div>
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
    >
      {{ error }}
    </div>

    <template v-if="config">
      <PageTabs
        v-model="activeTab"
        :tabs="tabs"
        :aria-label="t('settingsMediaManagement.tabsAria')"
      />

      <!-- Naming Templates -->
      <Card v-if="activeTab === 'naming'">
        <CardHeader>
          <div class="flex flex-wrap items-center justify-between gap-3">
            <div>
              <CardTitle class="flex items-center gap-2">
                <FileCodeCorner class="size-4" />
                {{ t('settingsMediaManagement.namingTitle') }}
              </CardTitle>
              <CardDescription>
                {{ t('settingsMediaManagement.namingDesc') }}
              </CardDescription>
            </div>
            <div class="flex flex-wrap items-center gap-1.5">
              <Button size="sm" variant="outline" @click="applyPreset('trash')">
                <Sparkles class="size-3.5" />
                {{ t('settingsMediaManagement.trashPreset') }}
              </Button>
              <Button size="sm" variant="outline" @click="applyPreset('plex')">{{ t('settingsMediaManagement.plexPreset') }}</Button>
              <Button size="sm" variant="outline" @click="applyPreset('jellyfin')">{{ t('settingsMediaManagement.jellyfinPreset') }}</Button>
              <Badge
                v-if="isDirty"
                variant="outline"
                class="border-amber-500/40 bg-amber-500/10 text-[10px] text-amber-700 dark:text-amber-300"
              >
                {{ t('settingsMediaManagement.unsavedChanges') }}
              </Badge>
              <Button size="sm" :disabled="saving" @click="save">
                <Save class="size-3.5" />
                {{ saving ? t('common.saving') : t('settingsMediaManagement.saveSettings') }}
              </Button>
            </div>
          </div>
        </CardHeader>
        <CardContent class="space-y-5">
          <!-- Toggles & Sanitization -->
          <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
            <label class="flex min-h-10 sm:min-h-8 cursor-pointer items-center gap-2 text-sm">
              <input v-model="config.rename_movies" type="checkbox" class="size-4 accent-primary" />
              {{ t('settingsMediaManagement.renameMovies') }}
            </label>
            <label class="flex min-h-10 sm:min-h-8 cursor-pointer items-center gap-2 text-sm">
              <input v-model="config.rename_episodes" type="checkbox" class="size-4 accent-primary" />
              {{ t('settingsMediaManagement.renameEpisodes') }}
            </label>
            <label class="flex min-h-10 sm:min-h-8 cursor-pointer items-center gap-2 text-sm">
              <input
                v-model="config.replace_illegal_characters"
                type="checkbox"
                class="size-4 accent-primary"
              />
              {{ t('settingsMediaManagement.replaceIllegal') }}
            </label>
          </div>
          <p class="text-xs text-muted-foreground">
            {{ t('settingsMediaManagement.folderFormatsNote') }}
          </p>

          <div class="grid gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="mm-colon-replacement">{{ t('settingsMediaManagement.colonReplacementLabel') }}</Label>
              <select
                id="mm-colon-replacement"
                v-model="config.colon_replacement"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-2.5 text-base sm:text-sm"
              >
                <option value="smart">{{ t('settingsMediaManagement.colonSmart') }}</option>
                <option value="space_dash_space">{{ t('settingsMediaManagement.colonSpaceDashSpace') }}</option>
                <option value="space_dash">{{ t('settingsMediaManagement.colonSpaceDash') }}</option>
                <option value="dash">{{ t('settingsMediaManagement.colonDash') }}</option>
                <option value="delete">{{ t('settingsMediaManagement.colonDelete') }}</option>
              </select>
            </div>
            <div class="space-y-1.5">
              <Label for="mm-multi-episode-style">{{ t('settingsMediaManagement.multiEpisodeStyleLabel') }}</Label>
              <select
                id="mm-multi-episode-style"
                v-model="config.multi_episode_style"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-2.5 text-base sm:text-sm"
              >
                <option value="prefixed_range">{{ t('settingsMediaManagement.multiPrefixedRange') }}</option>
                <option value="range">{{ t('settingsMediaManagement.multiRange') }}</option>
                <option value="extend">{{ t('settingsMediaManagement.multiExtend') }}</option>
                <option value="scene">{{ t('settingsMediaManagement.multiScene') }}</option>
                <option value="repeat">{{ t('settingsMediaManagement.multiRepeat') }}</option>
                <option value="duplicate">{{ t('settingsMediaManagement.multiDuplicate') }}</option>
              </select>
            </div>
          </div>

          <!-- Movie Templates -->
          <div class="space-y-3 border-t pt-4">
            <h3 class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">{{ t('common.movies') }}</h3>
            <div class="space-y-1.5">
              <Label>{{ t('settingsMediaManagement.movieFolderFormat') }}</Label>
              <Input
                v-model="config.movie_folder_format"
                class="font-mono text-base sm:text-xs"
                @focus="activeTemplateField = 'movie_folder_format'"
              />
            </div>
            <div class="space-y-1.5">
              <Label>{{ t('settingsMediaManagement.movieFileFormat') }}</Label>
              <Input
                v-model="config.movie_file_format"
                class="font-mono text-base sm:text-xs"
                @focus="activeTemplateField = 'movie_file_format'"
              />
              <p
                v-if="movieMultiVersionHint"
                class="rounded-md border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-xs text-amber-200"
              >
                {{ movieMultiVersionHint }}
              </p>
            </div>
          </div>

          <!-- TV & Anime Templates -->
          <div class="space-y-3 border-t pt-4">
            <h3 class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
              {{ t('settingsMediaManagement.tvAndAnimeHeading') }}
            </h3>
            <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
              <div class="space-y-1.5 sm:col-span-1">
                <Label>{{ t('settingsMediaManagement.seriesFolderFormat') }}</Label>
                <Input
                  v-model="config.series_folder_format"
                  class="font-mono text-base sm:text-xs"
                  @focus="activeTemplateField = 'series_folder_format'"
                />
              </div>
              <div class="space-y-1.5">
                <Label>{{ t('settingsMediaManagement.seasonFolderFormat') }}</Label>
                <Input
                  v-model="config.season_folder_format"
                  class="font-mono text-base sm:text-xs"
                  @focus="activeTemplateField = 'season_folder_format'"
                />
              </div>
              <div class="space-y-1.5">
                <Label>{{ t('settingsMediaManagement.specialsFolderFormat') }}</Label>
                <Input
                  v-model="config.specials_folder_format"
                  class="font-mono text-base sm:text-xs"
                  @focus="activeTemplateField = 'specials_folder_format'"
                />
              </div>
            </div>
            <div class="space-y-1.5">
              <Label>{{ t('settingsMediaManagement.standardEpisodeFormat') }}</Label>
              <Input
                v-model="config.standard_episode_format"
                class="font-mono text-base sm:text-xs"
                @focus="activeTemplateField = 'standard_episode_format'"
              />
            </div>
            <div class="space-y-1.5">
              <Label>{{ t('settingsMediaManagement.dailyEpisodeFormat') }}</Label>
              <Input
                v-model="config.daily_episode_format"
                class="font-mono text-base sm:text-xs"
                @focus="activeTemplateField = 'daily_episode_format'"
              />
            </div>
            <div class="space-y-1.5">
              <Label>{{ t('settingsMediaManagement.animeEpisodeFormat') }}</Label>
              <Input
                v-model="config.anime_episode_format"
                class="font-mono text-base sm:text-xs"
                @focus="activeTemplateField = 'anime_episode_format'"
              />
            </div>
          </div>

          <!-- Live Preview -->
          <div v-if="previews" class="space-y-2 rounded-lg border bg-muted/40 p-3.5 text-xs">
            <div class="flex items-center justify-between gap-2">
              <span class="font-semibold text-foreground">{{ t('settingsMediaManagement.livePreviewTitle') }}</span>
              <Button size="sm" variant="ghost" class="h-9 sm:h-7 text-xs" @click="showTokens = !showTokens">
                {{ showTokens ? t('settingsMediaManagement.hideTokens') : t('settingsMediaManagement.showTokens') }}
              </Button>
            </div>
            <div class="grid gap-1.5 font-mono text-[11px] text-muted-foreground">
              <div class="min-w-0 break-all">
                <span class="text-foreground/70">{{ t('settingsMediaManagement.previewMovie') }}</span>
                <span class="text-emerald-700 dark:text-emerald-300">{{ previews.movie_folder }}/{{ previews.movie_file }}</span>
              </div>
              <div class="min-w-0 break-all">
                <span class="text-foreground/70">{{ t('settingsMediaManagement.previewTvStandard') }}</span>
                <span class="text-sky-700 dark:text-sky-300">{{ previews.series_folder }}/{{ previews.season_folder }}/{{ previews.standard_episode }}</span>
              </div>
              <div class="min-w-0 break-all">
                <span class="text-foreground/70">{{ t('settingsMediaManagement.previewTvMultiEp') }}</span>
                <span class="text-sky-700 dark:text-sky-300">{{ previews.multi_episode }}</span>
              </div>
              <div class="min-w-0 break-all">
                <span class="text-foreground/70">{{ t('settingsMediaManagement.previewTvDaily') }}</span>
                <span class="text-sky-700 dark:text-sky-300">{{ previews.daily_episode }}</span>
              </div>
              <div class="min-w-0 break-all">
                <span class="text-foreground/70">{{ t('settingsMediaManagement.previewAnime') }}</span>
                <span class="text-violet-300">{{ previews.anime_episode }}</span>
              </div>
            </div>
          </div>

          <!-- Token Reference Drawer -->
          <div v-if="showTokens" class="space-y-2 rounded-lg border p-3">
            <p class="text-[11px] text-muted-foreground">
              {{ t('settingsMediaManagement.insertTokenHintPrefix') }} <span class="font-mono text-foreground">{{ activeTemplateField }}</span>:
            </p>
            <div class="grid gap-1.5 sm:grid-cols-2 lg:grid-cols-3 text-xs">
              <button
                v-for="tok in tokens"
                :key="tok.token"
                type="button"
                class="min-w-0 break-words rounded border bg-muted/30 px-2 py-1.5 text-left transition-colors hover:border-primary/50 hover:bg-muted/60 cursor-pointer"
                @click="insertToken(tok.token)"
              >
                <div class="font-mono text-[11px] font-medium text-foreground break-all">{{ tok.token }}</div>
                <div class="text-[11px] text-muted-foreground">{{ tok.description }} ({{ tok.example }})</div>
              </button>
            </div>
          </div>
        </CardContent>
      </Card>

      <!-- File Handling & Import Hygiene -->
      <Card v-else-if="activeTab === 'handling'">
        <CardHeader>
          <CardTitle class="flex items-center gap-2">
            <HardDrive class="size-4" />
            {{ t('settingsMediaManagement.handlingTitle') }}
          </CardTitle>
          <CardDescription>
            {{ t('settingsMediaManagement.handlingDesc') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="grid gap-3 sm:grid-cols-2">
            <label class="flex items-start gap-2.5 rounded-md border p-3 text-sm">
              <input v-model="config.use_hardlinks" type="checkbox" class="mt-0.5 size-4 accent-primary" />
              <div>
                <div class="font-medium">{{ t('settingsMediaManagement.useHardlinksTitle') }}</div>
                <div class="text-xs text-muted-foreground">
                  {{ t('settingsMediaManagement.useHardlinksDesc') }}
                </div>
              </div>
            </label>

            <label class="flex items-start gap-2.5 rounded-md border p-3 text-sm">
              <input v-model="config.use_ffprobe" type="checkbox" class="mt-0.5 size-4 accent-primary" />
              <div>
                <div class="flex items-center gap-2 font-medium">
                  {{ t('settingsMediaManagement.useFfprobeTitle') }}
                  <Badge :variant="ffprobeAvailable ? 'success' : 'secondary'" class="text-[10px]">
                    {{ ffprobeAvailable ? t('settingsMediaManagement.ffprobeInstalled') : t('settingsMediaManagement.ffprobeNotDetected') }}
                  </Badge>
                </div>
                <div class="text-xs text-muted-foreground">
                  {{ t('settingsMediaManagement.useFfprobeDesc') }}
                </div>
              </div>
            </label>

            <label class="flex items-start gap-2.5 rounded-md border p-3 text-sm">
              <input v-model="config.import_extra_files" type="checkbox" class="mt-0.5 size-4 accent-primary" />
              <div>
                <div class="font-medium">{{ t('settingsMediaManagement.importExtraTitle') }}</div>
                <div class="text-xs text-muted-foreground">
                  {{ t('settingsMediaManagement.importExtraDesc') }}
                </div>
              </div>
            </label>

            <label class="flex items-start gap-2.5 rounded-md border p-3 text-sm">
              <input v-model="config.delete_empty_folders" type="checkbox" class="mt-0.5 size-4 accent-primary" />
              <div>
                <div class="font-medium">{{ t('settingsMediaManagement.deleteEmptyTitle') }}</div>
                <div class="text-xs text-muted-foreground">
                  {{ t('settingsMediaManagement.deleteEmptyDesc') }}
                </div>
              </div>
            </label>

            <label class="flex items-start gap-2.5 rounded-md border p-3 text-sm">
              <input v-model="config.create_empty_folders" type="checkbox" class="mt-0.5 size-4 accent-primary" />
              <div>
                <div class="font-medium">{{ t('settingsMediaManagement.createEmptyTitle') }}</div>
                <div class="text-xs text-muted-foreground">
                  {{ t('settingsMediaManagement.createEmptyDesc') }}
                </div>
              </div>
            </label>

            <label class="flex items-start gap-2.5 rounded-md border p-3 text-sm">
              <input v-model="config.unmonitor_deleted_media" type="checkbox" class="mt-0.5 size-4 accent-primary" />
              <div>
                <div class="font-medium">{{ t('settingsMediaManagement.unmonitorDeletedTitle') }}</div>
                <div class="text-xs text-muted-foreground">
                  {{ t('settingsMediaManagement.unmonitorDeletedDesc') }}
                </div>
              </div>
            </label>

            <label
              class="flex items-start gap-2.5 rounded-md border p-3 text-sm sm:col-span-2"
              :class="readOnlyEnvLocked || config.read_only_mode ? 'border-amber-500/50 bg-amber-500/10' : ''"
            >
              <input
                :checked="readOnlyEnvLocked || config.read_only_mode"
                type="checkbox"
                :disabled="readOnlyEnvLocked"
                class="mt-0.5 size-4 accent-amber-600"
                @change="config.read_only_mode = ($event.target as HTMLInputElement).checked"
              />
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-2 font-medium">
                  <ShieldAlert class="size-4 text-amber-700 dark:text-amber-300" />
                  {{ t('settingsMediaManagement.readOnlyTitle') }}
                  <Badge
                    v-if="readOnlyEnvLocked"
                    variant="outline"
                    class="border-amber-500/50 text-[10px] text-amber-800 dark:text-amber-300"
                  >
                    {{ t('settingsMediaManagement.readOnlyLockedBadge') }}
                  </Badge>
                </div>
                <div class="text-xs text-muted-foreground">
                  {{ t('settingsMediaManagement.readOnlyDesc') }}
                </div>
              </div>
            </label>
          </div>

          <div class="grid gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label>{{ t('settingsMediaManagement.sidecarExtensionsLabel') }}</Label>
              <Input
                v-model="extraExtsText"
                :disabled="!config.import_extra_files"
                placeholder="srt, ass, ssa, sub, idx, vtt, nfo"
                class="font-mono text-base sm:text-xs"
              />
            </div>

            <div class="space-y-1.5">
              <Label>{{ t('settingsMediaManagement.minFreeSpaceLabel') }}</Label>
              <Input
                v-model.number="config.minimum_free_space_mb"
                type="number"
                min="0"
                placeholder="100"
                class="font-mono text-base sm:text-xs"
              />
              <p class="text-[11px] text-muted-foreground">
                {{ t('settingsMediaManagement.minFreeSpaceHint') }}
              </p>
            </div>
          </div>

          <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
            <div class="space-y-1.5 lg:col-span-2">
              <Label for="mm-recycle-path">{{ t('settingsMediaManagement.recyclePathLabel') }}</Label>
              <div class="flex gap-2">
                <Input
                  id="mm-recycle-path"
                  v-model="recyclePath"
                  placeholder="/data/media/.recycle"
                  class="min-w-0 flex-1 h-10 sm:h-9 font-mono text-base sm:text-xs"
                />
                <Button
                  size="sm"
                  variant="outline"
                  class="h-10 sm:h-9 shrink-0"
                  @click="showRecycleBrowser = !showRecycleBrowser"
                >
                  {{ t('settingsMediaManagement.browse') }}
                </Button>
              </div>
              <div
                v-if="!recyclePath.trim()"
                role="status"
                class="flex items-start gap-2 rounded-lg border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs text-amber-800 dark:text-amber-300"
              >
                <ShieldAlert class="mt-0.5 size-3.5 shrink-0" />
                <span>
                  <strong>{{ t('settingsMediaManagement.recycleNotConfiguredTitle') }}</strong>
                  {{ t('settingsMediaManagement.recycleNotConfiguredDesc') }}
                </span>
              </div>
            </div>

            <div class="space-y-1.5">
              <Label for="mm-recycle-days">{{ t('settingsMediaManagement.recycleCleanupDaysLabel') }}</Label>
              <Input
                id="mm-recycle-days"
                v-model.number="config.recycle_bin_cleanup_days"
                type="number"
                min="0"
                :disabled="!recyclePath.trim()"
                placeholder="7"
                class="h-10 sm:h-9 font-mono text-base sm:text-xs"
              />
              <p class="text-[11px] text-muted-foreground">
                {{ t('settingsMediaManagement.recycleCleanupDaysHint') }}
              </p>
            </div>
          </div>

          <FolderBrowser
            v-if="showRecycleBrowser"
            :initial-path="recyclePath || '/'"
            @select="(p) => { recyclePath = p; showRecycleBrowser = false }"
            @cancel="showRecycleBrowser = false"
          />

          <div class="grid gap-4 border-t pt-4 sm:grid-cols-2 lg:grid-cols-3">
            <label class="flex min-h-10 sm:min-h-8 cursor-pointer items-center gap-2 text-sm">
              <input v-model="config.set_permissions" type="checkbox" class="size-4 accent-primary" />
              {{ t('settingsMediaManagement.setPermissionsLabel') }}
            </label>
            <div class="space-y-1">
              <Label>{{ t('settingsMediaManagement.folderChmodLabel') }}</Label>
              <Input
                v-model="config.chmod_folder"
                :disabled="!config.set_permissions"
                class="font-mono text-base sm:text-xs"
              />
            </div>
            <div class="space-y-1">
              <Label>{{ t('settingsMediaManagement.fileChmodLabel') }}</Label>
              <Input
                v-model="config.chmod_file"
                :disabled="!config.set_permissions"
                class="font-mono text-base sm:text-xs"
              />
            </div>
          </div>

          <div class="flex items-center justify-end gap-2">
            <Badge
              v-if="isDirty"
              variant="outline"
              class="border-amber-500/40 bg-amber-500/10 text-[10px] text-amber-700 dark:text-amber-300"
            >
              {{ t('settingsMediaManagement.unsavedChanges') }}
            </Badge>
            <Button size="sm" :disabled="saving" @click="save">
              <Save class="size-3.5" />
              {{ saving ? t('common.saving') : t('settingsMediaManagement.saveSettings') }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <!-- Bulk Organize / Rename -->
      <Card v-else-if="activeTab === 'organize'">
        <CardHeader>
          <CardTitle class="flex items-center gap-2">
            <FolderSync class="size-4" />
            {{ t('settingsMediaManagement.organizeTitle') }}
          </CardTitle>
          <CardDescription>
            {{ t('settingsMediaManagement.organizeDesc') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div
            v-if="!canManageLibrary"
            class="rounded-md border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-200"
          >
            {{ t('settingsMediaManagement.organizeNoPermissionPrefix') }} <code class="font-mono">library.manage</code>{{ t('settingsMediaManagement.organizeNoPermissionSuffix') }}
          </div>
          <div
            v-if="isDirty"
            class="rounded-md border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-200"
          >
            {{ t('settingsMediaManagement.organizeDirtyWarning') }}
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <select
              v-model="selectedLibraryId"
              :aria-label="t('settingsMediaManagement.selectLibraryAria')"
              class="flex h-10 sm:h-9 w-full sm:w-auto sm:min-w-[220px] rounded-md border border-input bg-background px-2.5 text-base sm:text-sm"
            >
              <option v-for="lib in libraries" :key="lib.id" :value="lib.id">
                {{ lib.name }} ({{ lib.media_type }})
              </option>
            </select>
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-9"
              :disabled="!canManageLibrary || !selectedLibraryId || previewingOrganize || applyingOrganize"
              @click="runOrganizePreview(false)"
            >
              <FolderSync class="size-3.5" />
              {{ previewingOrganize ? t('settingsMediaManagement.calculating') : t('settingsMediaManagement.previewRename') }}
            </Button>
            <Button
              v-if="organizePreview && organizePreview.changes_count > 0"
              size="sm"
              class="h-10 sm:h-9"
              :disabled="!canManageLibrary || applyingOrganize || previewingOrganize"
              @click="organizeModalError = null; confirmOrganizeOpen = true"
            >
              {{ applyingOrganize ? t('settingsMediaManagement.renaming') : t('settingsMediaManagement.applyRenames', { count: organizePreview.changes_count }) }}
            </Button>
          </div>

          <div v-if="organizePreview" class="space-y-3">
            <div
              v-if="organizePreview.warnings && organizePreview.warnings.length > 0"
              class="rounded-md border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-200"
            >
              <p v-for="(w, idx) in organizePreview.warnings" :key="idx">{{ w }}</p>
            </div>
            <div class="flex flex-wrap gap-2 text-xs">
              <Badge variant="secondary">{{ t('settingsMediaManagement.totalFilesBadge', { count: organizePreview.total_files }) }}</Badge>
              <Badge :variant="organizePreview.changes_count > 0 ? 'default' : 'success'">
                {{ t('settingsMediaManagement.toRenameBadge', { count: organizePreview.changes_count }) }}
              </Badge>
              <Badge v-if="organizePreview.conflicts_count > 0" variant="destructive">
                {{ t('settingsMediaManagement.conflictsBadge', { count: organizePreview.conflicts_count }) }}
              </Badge>
              <Badge v-if="organizePreview.missing_count > 0" variant="outline">
                {{ t('settingsMediaManagement.missingOnDiskBadge', { count: organizePreview.missing_count }) }}
              </Badge>
            </div>

            <div v-if="changedPlans.length > 0" class="max-h-96 divide-y overflow-y-auto rounded-md border text-xs">
              <div v-for="plan in changedPlans" :key="plan.media_file_id" class="space-y-1 p-2.5">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <span class="font-medium">{{ plan.media_title }}</span>
                  <div class="flex shrink-0 items-center gap-1.5">
                    <Badge
                      v-if="plan.disambiguated"
                      variant="outline"
                      class="border-amber-500/40 bg-amber-500/10 text-[10px] text-amber-700 dark:text-amber-300"
                    >
                      {{ t('settingsMediaManagement.autoDisambiguated') }}
                    </Badge>
                    <Badge
                      :variant="plan.status === 'ready' ? 'success' : 'destructive'"
                      class="text-[10px] uppercase"
                    >
                      {{ plan.status }}
                    </Badge>
                  </div>
                </div>
                <div class="font-mono text-[11px] text-muted-foreground break-all">
                  {{ plan.current_relative_path }}
                </div>
                <div class="flex items-start gap-1.5 font-mono text-[11px] text-emerald-700 dark:text-emerald-300 break-all">
                  <ArrowRight class="mt-0.5 size-3 shrink-0" />
                  <span>{{ plan.target_relative_path }}</span>
                </div>
                <div v-if="plan.sidecars.length > 0" class="text-[11px] text-muted-foreground">
                  {{ t('settingsMediaManagement.sidecarsCount', { count: plan.sidecars.length }) }}
                </div>
                <div
                  v-if="plan.reason"
                  class="text-[11px]"
                  :class="plan.status === 'ready' ? 'text-amber-700 dark:text-amber-300' : 'text-destructive'"
                >
                  {{ plan.reason }}
                </div>
              </div>
            </div>
            <p v-else class="text-xs text-muted-foreground">
              {{ t('settingsMediaManagement.allFilesMatch') }}
            </p>
          </div>
        </CardContent>
      </Card>

      <!-- Tab 4: Import Exclusions -->
      <Card v-else-if="activeTab === 'exclusions'">
        <CardHeader class="p-4 sm:p-6">
          <CardTitle class="flex items-center gap-2 text-base">
            <Ban class="size-4" />
            {{ t('settingsMediaManagement.exclusionsTitle', { count: exclusions.length }) }}
          </CardTitle>
          <CardDescription>
            {{ t('settingsMediaManagement.exclusionsDesc') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
          <div
            v-if="!canManageLibrary"
            class="rounded-md border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-200"
          >
            {{ t('settingsMediaManagement.organizeNoPermissionPrefix') }} <code class="font-mono">library.manage</code>{{ t('settingsMediaManagement.exclusionsNoPermissionSuffix') }}
          </div>
          <div class="grid grid-cols-1 gap-3 rounded-md border p-3 sm:grid-cols-2 lg:grid-cols-4">
            <div class="space-y-1">
              <Label for="excl-media-type" class="text-xs">{{ t('settingsMediaManagement.mediaTypeLabel') }}</Label>
              <select
                id="excl-media-type"
                v-model="newExclType"
                :disabled="!canManageLibrary"
                class="flex h-10 w-full rounded-md border border-input bg-background px-2.5 text-base sm:h-9 sm:text-sm"
              >
                <option value="movies">{{ t('common.movies') }}</option>
                <option value="tv">{{ t('common.tvShows') }}</option>
                <option value="anime">{{ t('common.anime') }}</option>
              </select>
            </div>
            <div class="space-y-1">
              <Label for="excl-tmdb-id" class="text-xs">{{ t('settingsMediaManagement.tmdbIdLabel') }}</Label>
              <Input
                id="excl-tmdb-id"
                v-model="newExclTmdbId"
                type="number"
                min="1"
                :disabled="!canManageLibrary"
                :placeholder="t('settingsMediaManagement.tmdbIdPlaceholder')"
                class="h-10 text-base sm:h-9 sm:text-sm"
              />
            </div>
            <div class="space-y-1">
              <Label for="excl-title" class="text-xs">{{ t('settingsMediaManagement.titleLabel') }}</Label>
              <Input
                id="excl-title"
                v-model="newExclTitle"
                :disabled="!canManageLibrary"
                :placeholder="t('settingsMediaManagement.titlePlaceholder')"
                class="h-10 text-base sm:h-9 sm:text-sm"
              />
            </div>
            <div class="flex items-end gap-2">
              <div class="w-24 space-y-1">
                <Label for="excl-year" class="text-xs">{{ t('settingsMediaManagement.yearLabel') }}</Label>
                <Input
                  id="excl-year"
                  v-model="newExclYear"
                  type="number"
                  min="1880"
                  max="2100"
                  :disabled="!canManageLibrary"
                  placeholder="2010"
                  class="h-10 text-base sm:h-9 sm:text-sm"
                />
              </div>
              <Button
                size="sm"
                class="h-10 flex-1 sm:h-9"
                :disabled="!canManageLibrary || addingExclusion || !newExclTmdbId.trim() || !newExclTitle.trim()"
                @click="addExclusion"
              >
                <Plus class="size-3.5" />
                {{ addingExclusion ? t('settingsMediaManagement.adding') : t('settingsMediaManagement.add') }}
              </Button>
            </div>
          </div>

          <div v-if="exclusions.length > 0" class="space-y-2.5">
            <Input
              v-model="exclusionSearch"
              :placeholder="t('settingsMediaManagement.filterExclusionsPlaceholder')"
              class="h-10 text-base sm:h-8 sm:text-sm"
            />
            <div v-if="filteredExclusions.length > 0" class="divide-y rounded-md border">
              <div
                v-for="excl in filteredExclusions"
                :key="excl.id"
                class="flex flex-wrap items-center justify-between gap-3 p-3"
              >
                <div class="min-w-0 flex-1 space-y-0.5">
                  <div class="flex flex-wrap items-center gap-2 text-sm font-medium">
                    <span class="truncate">
                      {{ excl.title }}<span v-if="excl.year" class="text-muted-foreground"> ({{ excl.year }})</span>
                    </span>
                    <Badge variant="secondary" class="text-[10px] uppercase">{{ excl.media_type }}</Badge>
                    <Badge variant="outline" class="font-mono text-[10px]">TMDB #{{ excl.tmdb_id }}</Badge>
                  </div>
                  <p class="text-[11px] text-muted-foreground">
                    {{ t('settingsMediaManagement.excludedOn', { date: formatDate(excl.created_at, undefined, locale) }) }}
                  </p>
                </div>
                <Button
                  v-if="canManageLibrary"
                  size="sm"
                  variant="ghost"
                  class="h-10 sm:h-8 shrink-0 text-destructive hover:text-destructive"
                  :aria-label="t('settingsMediaManagement.removeExclusionAria', { title: excl.title })"
                  :disabled="deletingExclusionId === excl.id"
                  @click="exclusionModalError = null; confirmExclusion = excl"
                >
                  <Trash2 class="size-4" />
                  {{ t('settingsMediaManagement.remove') }}
                </Button>
              </div>
            </div>
            <p v-else class="rounded-lg border border-dashed p-4 text-center text-xs text-muted-foreground">
              {{ t('settingsMediaManagement.noMatchingExclusions', { query: exclusionSearch }) }}
            </p>
          </div>

          <p v-else class="rounded-lg border border-dashed p-6 text-center text-xs text-muted-foreground">
            {{ t('settingsMediaManagement.noExclusionsPrefix') }}
            <span class="font-medium text-foreground">{{ t('settingsMediaManagement.noExclusionsStrong') }}</span>
            {{ t('settingsMediaManagement.noExclusionsSuffix') }}
          </p>
        </CardContent>
      </Card>

      <!-- Confirm Bulk Organize Modal -->
      <div
        v-if="confirmOrganizeOpen && organizePreview"
        role="dialog"
        aria-modal="true"
        :aria-label="t('settingsMediaManagement.confirmOrganizeAria', { count: organizePreview.changes_count })"
        class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
      >
        <Card class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden shadow-2xl">
          <CardHeader class="shrink-0 p-4 sm:p-6">
            <CardTitle class="text-base">{{ t('settingsMediaManagement.confirmOrganizeTitle', { count: organizePreview.changes_count }) }}</CardTitle>
            <CardDescription>
              {{ t('settingsMediaManagement.confirmOrganizeDesc', { count: organizePreview.changes_count }) }}
            </CardDescription>
          </CardHeader>
          <CardContent v-if="organizeModalError" class="pt-0">
            <div class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive">
              {{ organizeModalError }}
            </div>
          </CardContent>
          <div class="flex shrink-0 justify-end gap-2 border-t p-4 sm:px-6">
            <Button
              size="sm"
              variant="ghost"
              class="min-h-10 sm:min-h-9"
              :disabled="applyingOrganize"
              @click="confirmOrganizeOpen = false"
            >
              {{ t('common.cancel') }}
            </Button>
            <Button
              size="sm"
              class="min-h-10 sm:min-h-9"
              :disabled="applyingOrganize"
              @click="applyOrganize"
            >
              {{ applyingOrganize ? t('settingsMediaManagement.renaming') : t('settingsMediaManagement.confirmRename') }}
            </Button>
          </div>
        </Card>
      </div>

      <!-- Confirm Remove Exclusion Modal -->
      <div
        v-if="confirmExclusion"
        role="dialog"
        aria-modal="true"
        :aria-label="t('settingsMediaManagement.removeExclusionModalAria')"
        class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
      >
        <Card class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden shadow-2xl">
          <CardHeader class="shrink-0 p-4 sm:p-6">
            <CardTitle class="text-base text-destructive">{{ t('settingsMediaManagement.removeExclusionModalTitle') }}</CardTitle>
            <CardDescription>
              {{ t('settingsMediaManagement.removeExclusionModalPrefix') }}
              <span class="font-medium text-foreground">{{ confirmExclusion.title }}</span>
              {{ t('settingsMediaManagement.removeExclusionModalSuffix', { tmdbId: confirmExclusion.tmdb_id }) }}
            </CardDescription>
          </CardHeader>
          <CardContent v-if="exclusionModalError" class="pt-0">
            <div class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive">
              {{ exclusionModalError }}
            </div>
          </CardContent>
          <div class="flex shrink-0 justify-end gap-2 border-t p-4 sm:px-6">
            <Button
              size="sm"
              variant="ghost"
              class="min-h-10 sm:min-h-9"
              :disabled="Boolean(deletingExclusionId)"
              @click="confirmExclusion = null"
            >
              {{ t('common.cancel') }}
            </Button>
            <Button
              size="sm"
              variant="destructive"
              class="min-h-10 sm:min-h-9"
              :disabled="deletingExclusionId === confirmExclusion.id"
              @click="confirmExclusion && removeExclusion(confirmExclusion)"
            >
              {{ deletingExclusionId === confirmExclusion.id ? t('settingsMediaManagement.removing') : t('settingsMediaManagement.remove') }}
            </Button>
          </div>
        </Card>
      </div>
    </template>
  </div>
</template>

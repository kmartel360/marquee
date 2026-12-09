<script setup lang="ts">
import {
  ArrowLeft,
  ArrowRight,
  Bookmark,
  BookmarkCheck,
  Calendar,
  Check,
  ChevronDown,
  ChevronRight,
  Download,
  ExternalLink,
  FileVideoCamera,
  Film,
  FolderSearch,
  FolderSync,
  HardDrive,
  Layers,
  Link2,
  LoaderCircle,
  Pencil,
  Plus,
  RefreshCw,
  Search,
  Sparkles,
  Trash2,
  Tv,
  Wrench,
  X,
  Zap,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRoute, useRouter } from 'vue-router'
import AnimeMetadataPanel from '@/components/AnimeMetadataPanel.vue'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { ApiError, apiFetch, getBasePath } from '@/lib/api'
import { formatDateTime } from '@/lib/format'
import { useShellStore } from '@/stores/shell'
import {
  MINIMUM_AVAILABILITY_OPTIONS,
  MONITOR_PRESET_OPTIONS,
  type QualityProfileOption,
  SERIES_TYPE_OPTIONS,
  type SearchLibraryOption,
} from '@/lib/search'
import { useAuthStore } from '@/stores/auth'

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
  quality_tier?: string | null
  custom_format_score?: number | null
  edition?: string | null
  original_filename?: string | null
}

interface VersionTarget {
  id: string
  library_id: string
  root_folder_id?: string
  label: string
  folder_path: string
  quality_profile_id?: string | null
  quality_profile_name?: string | null
  monitored: boolean
  monitor_preset?: string
  edition: string | null
  minimum_availability?: string | null
  tags?: string[]
  cutoff_met?: boolean
  total_size_bytes?: number
  files: MediaFile[]
}

interface EpisodeVersionStatus {
  version_target_id: string
  label: string
  monitored: boolean
  has_file: boolean
  quality_tier: string | null
}

interface EpisodeItem {
  id: string
  season_number: number
  episode_number: number
  absolute_number: number | null
  title: string | null
  air_date: string | null
  air_timestamp?: string | null
  has_file: boolean
  version_status?: EpisodeVersionStatus[]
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
  in_cinemas_date?: string | null
  digital_release_date?: string | null
  physical_release_date?: string | null
  minimum_availability?: string
  collection_tmdb_id?: number | null
  collection_name?: string | null
  series_type?: string
  use_season_folders?: boolean
  broadcast_type?: string | null
  network_name?: string | null
  tvmaze_id?: number | null
  anilist_id?: number | null
  anidb_id?: number | null
  mal_id?: number | null
  episode_ordering?: string
  tmdb_episode_group_id?: string | null
  aliases?: string[]
  tags?: string[]
  last_metadata_sync_at?: string | null
  versions: VersionTarget[]
  seasons: SeasonItem[]
  recycle_bin_path?: string | null
}

interface TmdbResult {
  tmdb_id: number
  title: string
  year: number | null
  poster_url: string | null
}

interface OrganizePlan {
  media_file_id: string
  version_target_id: string
  version_label: string
  root_folder_path: string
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

interface ScoredRelease {
  release_token: string
  release: {
    indexer_id: string
    indexer_name: string
    protocol: string
    title: string
    guid: string
    download_url: string
    info_url: string | null
    size_bytes: number | null
    publish_date: string | null
    age_hours: number | null
    seeders: number | null
    peers: number | null
    download_volume_factor: number | null
    language: string | null
  }
  parsed: {
    resolution: string | null
    quality_source: string | null
    video_codec: string | null
    hdr_format: string | null
    audio_codec: string | null
    audio_channels: string | null
    edition: string | null
    release_group: string | null
    languages: string[]
  }
  quality: string
  languages: string[]
  indexer_priority: number
  evaluation: {
    quality: string
    quality_rank: number | null
    quality_allowed: boolean
    custom_format_score: number
    matched_formats: { id: string; name: string; score: number }[]
    accepted: boolean
    rejection_reasons: string[]
  } | null
  seadex?: {
    is_best: boolean
    dual_audio: boolean
    release_group: string | null
    matched_by: string
    notes: string | null
  } | null
  edition_match?: boolean | null
  accepted: boolean
  rejection_reasons: string[]
}

interface IndexerSearchStatus {
  indexer_id: string
  indexer_name: string
  protocol: string
  status: string
  results_count: number
  elapsed_ms: number
  error: string | null
}

interface InteractiveSearchResponse {
  query_used: string
  profile_id: string | null
  profile_name: string | null
  indexer_statuses: IndexerSearchStatus[]
  releases: ScoredRelease[]
}

interface AutoSearchResponse {
  query_used: string
  profile_name: string | null
  indexer_statuses: IndexerSearchStatus[]
  total_found: number
  accepted_count: number
  grabbed: {
    title: string
    indexer_name: string
    protocol: string
    quality: string
    custom_format_score: number
    size_bytes: number | null
    client_name: string
    category: string
  } | null
  message: string
}

const { t, locale } = useI18n()
const route = useRoute()
const router = useRouter()
const auth = useAuthStore()

const item = ref<MediaItemDetail | null>(null)
const libraries = ref<SearchLibraryOption[]>([])
const profiles = ref<QualityProfileOption[]>([])
const notice = ref<string | null>(null)
const noticeTone = ref<'success' | 'info'>('success')
const error = ref<string | null>(null)
const activeVersionId = ref<string>('')
const refreshing = ref(false)
const rescanning = ref(false)

// TV season accordion & filter state
const expandedSeasons = ref<Record<string, boolean>>({})
const episodeFilter = ref<'all' | 'missing' | 'on_disk'>('all')

// Edit Media Item drawer
const showEdit = ref(false)
const editQualityProfileId = ref('')
const editMinAvail = ref('released')
const editSeriesType = ref('standard')
const editSeasonFolders = ref(true)
const editTags = ref('')
const savingEdit = ref(false)

// Add Version drawer
const EDITION_PRESETS = ['Extended', "Director's Cut", 'IMAX', 'Unrated', 'Theatrical'] as const
const showAddVersion = ref(false)
const newVerLibraryId = ref('')
const newVerRootFolderId = ref('')
const newVerProfileId = ref('')
const newVerEdition = ref('')
const newVerPreset = ref('all')
const addingVersion = ref(false)

// Delete Modal
const showDeleteModal = ref(false)
const deleteFiles = ref(false)
const addExclusion = ref(false)
const deleteConfirmInput = ref('')
const deleting = ref(false)
const deleteModalError = ref<string | null>(null)

const totalIndexedFileCount = computed(() =>
  (item.value?.versions ?? []).reduce((sum, v) => sum + v.files.length, 0),
)
const totalIndexedSizeBytes = computed(() =>
  (item.value?.versions ?? []).reduce((sum, v) => sum + (v.total_size_bytes || 0), 0),
)
const requiresTypedDeleteConfirm = computed(() => {
  if (!item.value || !deleteFiles.value || totalIndexedFileCount.value === 0) return false
  return item.value.media_type !== 'movies' || totalIndexedFileCount.value > 1
})
const typedDeleteConfirmed = computed(() => {
  if (!requiresTypedDeleteConfirm.value) return true
  const entered = deleteConfirmInput.value.trim()
  if (!entered) return false
  const title = item.value?.title.trim() ?? ''
  return entered === 'DELETE' || (title.length > 0 && entered.toLowerCase() === title.toLowerCase())
})

// Remove Version confirmation modal
const versionToRemove = ref<VersionTarget | null>(null)
const removingVersion = ref(false)
const removeVersionError = ref<string | null>(null)

// File match & delete modals
const fileToMatch = ref<MediaFile | null>(null)
const matchEpisodeId = ref('')
const savingFileMatch = ref(false)
const fileMatchError = ref<string | null>(null)
const fileToDelete = ref<MediaFile | null>(null)
const deletingFile = ref(false)
const fileDeleteError = ref<string | null>(null)

// Modal-scoped search & organize errors
const searchModalError = ref<string | null>(null)
const organizeErrors = ref<string[]>([])
const organizeHasFailures = ref(false)

// Fix Match state
const showFixMatch = ref(false)
const matchQuery = ref('')
const matchResults = ref<TmdbResult[]>([])
const matching = ref(false)

// Organize / Rename state
const showOrganize = ref(false)
const organizeScopeMode = ref<'all' | 'version'>('all')
const organizePreview = ref<OrganizePreview | null>(null)
const loadingOrganize = ref(false)
const applyingOrganize = ref(false)
const organizeNotice = ref<string | null>(null)

// Interactive & Auto Search state
const showSearchMenu = ref(false)
const autoSearchingKey = ref<string | null>(null)
const autoSearching = computed(() => autoSearchingKey.value !== null)
const showSearchModal = ref(false)
const searchContextLabel = ref('')
const searchTargetVersionId = ref<string | null>(null)
const searchTargetEpisodeIds = ref<string[]>([])
const searchingReleases = ref(false)
const searchResp = ref<InteractiveSearchResponse | null>(null)
const grabbingToken = ref<string | null>(null)
const releaseFilterText = ref('')
const showAllReleases = ref(false)
const releaseSort = ref<'best' | 'score' | 'size' | 'age' | 'seeders'>('best')
let searchSeq = 0

let eventSource: EventSource | null = null

const canManage = computed(() => auth.user?.permissions.includes('library.manage') ?? false)
const canDelete = computed(() => auth.user?.permissions.includes('library.delete') ?? false)
const canQueueManage = computed(() => auth.user?.permissions.includes('queue.manage') ?? false)
const isMovie = computed(() => item.value?.media_type === 'movies')
const isSeries = computed(() => item.value != null && item.value.media_type !== 'movies')

const matchingLibraries = computed(() =>
  item.value ? libraries.value.filter((l) => l.media_type === item.value?.media_type) : [],
)

const compatibleProfiles = computed(() =>
  item.value
    ? profiles.value.filter(
        (p) => p.media_type === 'any' || p.media_type === item.value?.media_type,
      )
    : profiles.value,
)

const newVerRootFolders = computed(
  () => matchingLibraries.value.find((l) => l.id === newVerLibraryId.value)?.root_folders ?? [],
)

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

// Series-specific computed helpers
const regularSeasons = computed(
  () => item.value?.seasons.filter((s) => s.season_number > 0) ?? [],
)

const hasSpecials = computed(
  () => item.value?.seasons.some((s) => s.season_number === 0) ?? false,
)

const totalRegularEpisodes = computed(() =>
  regularSeasons.value.reduce((sum, s) => sum + s.episodes.length, 0),
)

const onDiskRegularEpisodes = computed(() =>
  regularSeasons.value.reduce(
    (sum, s) => sum + s.episodes.filter((e) => episodeHasFile(e)).length,
    0,
  ),
)

const sortedSeasons = computed(() => {
  if (!item.value) return []
  return [...item.value.seasons].sort((a, b) => {
    if (a.season_number === 0) return 1
    if (b.season_number === 0) return -1
    return b.season_number - a.season_number
  })
})

const activeVersionEpisodeFiles = computed(() => {
  const map = new Map<string, MediaFile>()
  if (!activeVersion.value) return map
  for (const f of activeVersion.value.files) {
    if (f.episode_id) map.set(f.episode_id, f)
  }
  return map
})

const activeVersionEpisodeFileList = computed(() => {
  const map = new Map<string, MediaFile[]>()
  if (!activeVersion.value) return map
  for (const f of activeVersion.value.files) {
    if (!f.episode_id) continue
    const list = map.get(f.episode_id)
    if (list) list.push(f)
    else map.set(f.episode_id, [f])
  }
  return map
})

const unmatchedSeriesFiles = computed(() => {
  if (!isSeries.value || !activeVersion.value) return []
  return activeVersion.value.files.filter((f) => !f.episode_id)
})

function filesForEpisode(episodeId: string): MediaFile[] {
  return activeVersionEpisodeFileList.value.get(episodeId) ?? []
}

const hasAnyEpisodes = computed(() =>
  (item.value?.seasons ?? []).some((s) => s.episodes.length > 0),
)

function openMatchFile(f: MediaFile) {
  fileToMatch.value = f
  matchEpisodeId.value = f.episode_id ?? ''
}

async function saveFileMatch() {
  if (!item.value || !fileToMatch.value) return
  savingFileMatch.value = true
  fileMatchError.value = null
  try {
    const updated = await apiFetch<MediaItemDetail>(
      `/api/v1/library/items/${item.value.id}/files/${fileToMatch.value.id}`,
      {
        method: 'PATCH',
        body: JSON.stringify({
          episode_id: matchEpisodeId.value || null,
        }),
      },
    )
    item.value = updated
    notice.value = matchEpisodeId.value
      ? t('media.notices.fileLinked')
      : t('media.notices.fileUnlinked')
    fileToMatch.value = null
  } catch (e) {
    fileMatchError.value = e instanceof ApiError ? formatApiError(e, 'media.notices.fileMatchFailed') : t('media.notices.fileMatchFailed')
  } finally {
    savingFileMatch.value = false
  }
}

function openDeleteFile(f: MediaFile) {
  fileDeleteError.value = null
  fileToDelete.value = f
}

async function confirmDeleteFile() {
  if (!item.value || !fileToDelete.value) return
  deletingFile.value = true
  fileDeleteError.value = null
  try {
    const deletedPath = fileToDelete.value.relative_path
    const updated = await apiFetch<MediaItemDetail>(
      `/api/v1/library/items/${item.value.id}/files/${fileToDelete.value.id}`,
      { method: 'DELETE' },
    )
    item.value = updated
    notice.value = t('media.notices.fileDeleted', { path: deletedPath })
    fileToDelete.value = null
  } catch (e) {
    fileDeleteError.value = e instanceof ApiError ? formatApiError(e, 'media.notices.fileDeleteFailed') : t('media.notices.fileDeleteFailed')
  } finally {
    deletingFile.value = false
  }
}

const tmdbExternalUrl = computed(() => {
  if (!item.value?.tmdb_id) return null
  const kind = item.value.media_type === 'movies' ? 'movie' : 'tv'
  return `https://www.themoviedb.org/${kind}/${item.value.tmdb_id}`
})

const imdbExternalUrl = computed(() => {
  if (!item.value?.imdb_id) return null
  return `https://www.imdb.com/title/${item.value.imdb_id}`
})

function originalFilenameDiffers(file: MediaFile): boolean {
  const orig = file.original_filename?.trim()
  if (!orig) return false
  const currentBase = file.relative_path.split(/[\\/]/).pop()?.trim() ?? ''
  return orig.toLowerCase() !== currentBase.toLowerCase()
}

function formatSize(bytes: number | null | undefined): string {
  if (!bytes || bytes <= 0) return '—'
  const gb = bytes / (1024 * 1024 * 1024)
  if (gb >= 1) return `${gb.toFixed(2)} GB`
  const mb = bytes / (1024 * 1024)
  return `${mb.toFixed(1)} MB`
}

function formatAge(ageHours: number | null | undefined): string {
  if (ageHours == null || !Number.isFinite(ageHours) || ageHours < 0) return '—'
  if (ageHours < 1) return '< 1h'
  if (ageHours < 24) return `${Math.round(ageHours)}h`
  const days = ageHours / 24
  if (days < 365) return `${Math.round(days)}d`
  return `${(days / 365).toFixed(1)}y`
}

function protocolLabel(protocol: string): string {
  const lower = protocol.toLowerCase()
  if (lower === 'newznab' || lower === 'usenet') return 'NZB'
  if (lower === 'torznab' || lower === 'torrent') return 'Torrent'
  return protocol.toUpperCase()
}

function formatScore(score: number): string {
  return score > 0 ? `+${score}` : String(score)
}

const rejectedReleaseCount = computed(
  () => (searchResp.value?.releases ?? []).filter((r) => !r.accepted).length,
)

const displayedReleases = computed(() => {
  const list = searchResp.value?.releases ?? []
  const filterByProfile = Boolean(searchResp.value?.profile_id) && !showAllReleases.value
  const q = releaseFilterText.value.trim().toLowerCase()
  const filtered = list.filter((r) => {
    if (filterByProfile && !r.accepted) return false
    if (!q) return true
    return (
      r.release.title.toLowerCase().includes(q) ||
      r.release.indexer_name.toLowerCase().includes(q) ||
      (r.evaluation?.quality || r.quality || '').toLowerCase().includes(q) ||
      (r.languages ?? []).some((l) => l.toLowerCase().includes(q))
    )
  })

  if (releaseSort.value === 'best') return filtered

  return [...filtered].sort((a, b) => {
    switch (releaseSort.value) {
      case 'score':
        return (
          (b.evaluation?.custom_format_score ?? 0) - (a.evaluation?.custom_format_score ?? 0)
        )
      case 'size':
        return (b.release.size_bytes ?? 0) - (a.release.size_bytes ?? 0)
      case 'age':
        return (a.release.age_hours ?? Number.MAX_SAFE_INTEGER) - (b.release.age_hours ?? Number.MAX_SAFE_INTEGER)
      case 'seeders':
        return (b.release.seeders ?? -1) - (a.release.seeders ?? -1)
      default:
        return 0
    }
  })
})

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
  if (!status) return t('media.unknownStatus')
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

function epStatusForActive(ep: EpisodeItem): EpisodeVersionStatus | undefined {
  if (!ep.version_status || ep.version_status.length === 0) return undefined
  if (!activeVersion.value) return ep.version_status[0]
  return ep.version_status.find((s) => s.version_target_id === activeVersion.value?.id)
}

function episodeHasFile(ep: EpisodeItem): boolean {
  if (activeVersionEpisodeFiles.value.has(ep.id)) return true
  const st = epStatusForActive(ep)
  if (st) return st.has_file
  return ep.has_file
}

function fileQualityLabel(f: MediaFile): string | null {
  if (f.quality_source && f.resolution) return `${f.quality_source}-${f.resolution}`
  return f.resolution || f.quality_source || null
}

function parseLocalAirDate(airDate: string | null): Date | null {
  if (!airDate) return null
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(airDate.trim())
  if (!m) {
    const parsed = new Date(airDate)
    return Number.isNaN(parsed.getTime()) ? null : parsed
  }
  return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]), 12, 0, 0)
}

function isEpisodeUpcoming(ep: EpisodeItem): boolean {
  if (ep.air_timestamp) {
    const ts = Date.parse(ep.air_timestamp)
    if (!Number.isNaN(ts)) return ts > Date.now()
  }
  const d = parseLocalAirDate(ep.air_date)
  if (!d) return false
  const now = new Date()
  const todayNoon = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 12, 0, 0)
  return d.getTime() > todayNoon.getTime()
}

function formatEpisodeAirDate(airDate: string | null): string {
  const d = parseLocalAirDate(airDate)
  if (!d) return airDate || ''
  try {
    return new Intl.DateTimeFormat(locale.value, {
      month: 'short',
      day: 'numeric',
      year: 'numeric',
    }).format(d)
  } catch {
    return airDate || ''
  }
}

function formatEpisodeAirRelative(ep: EpisodeItem): string | null {
  const d = parseLocalAirDate(ep.air_date)
  if (!d) return null
  const now = new Date()
  const todayNoon = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 12, 0, 0)
  const diffDays = Math.round((d.getTime() - todayNoon.getTime()) / 86_400_000)
  if (diffDays === 0) return 'Today'
  if (diffDays === 1) return 'Tomorrow'
  if (diffDays === -1) return 'Yesterday'
  if (diffDays > 1 && diffDays <= 90) return `In ${diffDays}d`
  if (diffDays < -1 && diffDays >= -30) return `${Math.abs(diffDays)}d ago`
  if (diffDays < -30 && diffDays >= -330) return `${Math.round(Math.abs(diffDays) / 30)}mo ago`
  return null
}

function seasonAllMonitored(season: SeasonItem): boolean {
  if (season.episodes.length === 0) return false
  return season.episodes.every((ep) => epStatusForActive(ep)?.monitored ?? true)
}

function filteredEpisodesForSeason(season: SeasonItem): EpisodeItem[] {
  if (episodeFilter.value === 'missing') {
    return season.episodes.filter((e) => !episodeHasFile(e))
  }
  if (episodeFilter.value === 'on_disk') {
    return season.episodes.filter((e) => episodeHasFile(e))
  }
  return season.episodes
}

function toggleSeason(seasonId: string) {
  expandedSeasons.value[seasonId] = !expandedSeasons.value[seasonId]
}

function initExpandedSeasons(seasons: SeasonItem[]) {
  const next: Record<string, boolean> = {}
  for (const s of seasons) {
    if (s.season_number === 0) {
      next[s.id] = false
    } else {
      const onDisk = s.episodes.filter((e) => e.has_file).length
      next[s.id] = s.episodes.length > 0 && onDisk < s.episodes.length
    }
  }
  expandedSeasons.value = next
}

let loadSeq = 0

function syncEditFieldsFromItem(loaded: MediaItemDetail) {
  const currentTarget =
    loaded.versions.find((v) => v.id === activeVersionId.value) ?? loaded.versions[0] ?? null
  editQualityProfileId.value = currentTarget?.quality_profile_id ?? ''
  editMinAvail.value = loaded.minimum_availability ?? 'released'
  editSeriesType.value = loaded.series_type ?? 'standard'
  editSeasonFolders.value = loaded.use_season_folders ?? true
  editTags.value = (loaded.tags ?? []).join(', ')
}

function buildProfilePatchPayload(vt: VersionTarget, nextProfileId: string): Record<string, unknown> {
  if (!nextProfileId) {
    return { clear_quality_profile: true }
  }
  const payload: Record<string, unknown> = { quality_profile_id: nextProfileId }
  const nextProfile = compatibleProfiles.value.find((p) => p.id === nextProfileId)
  if (nextProfile) {
    const currentLabel = vt.label.trim().toLowerCase()
    const prevProfileName = (vt.quality_profile_name ?? '').trim().toLowerCase()
    if (!currentLabel || currentLabel === 'default' || (prevProfileName && currentLabel === prevProfileName)) {
      payload.label = nextProfile.name
    }
  }
  return payload
}

const backToLibraryPath = computed(() => {
  const libId = activeVersion.value?.library_id || item.value?.versions[0]?.library_id
  return libId ? `/library/${libId}` : '/'
})

async function load(opts?: { preserveOrganize?: boolean; background?: boolean }) {
  const seq = ++loadSeq
  if (!opts?.background && !opts?.preserveOrganize) {
    error.value = null
    showOrganize.value = false
    organizePreview.value = null
    organizeNotice.value = null
    organizeErrors.value = []
    organizeHasFailures.value = false
  }
  if (!opts?.background) {
    showFixMatch.value = false
  }
  try {
    const [loaded, libs, profs] = await Promise.all([
      apiFetch<MediaItemDetail>(`/api/v1/library/items/${route.params.id}`),
      opts?.background
        ? Promise.resolve(libraries.value)
        : apiFetch<SearchLibraryOption[]>('/api/v1/libraries').catch(() => []),
      opts?.background
        ? Promise.resolve(profiles.value)
        : apiFetch<QualityProfileOption[]>('/api/v1/quality/profiles').catch(() => []),
    ])
    if (seq !== loadSeq) return
    item.value = loaded
    if (!opts?.background) {
      libraries.value = libs
      profiles.value = profs
      matchQuery.value = loaded.title
      syncEditFieldsFromItem(loaded)
      initExpandedSeasons(loaded.seasons)
    } else if (!showEdit.value) {
      syncEditFieldsFromItem(loaded)
    }
    if (
      loaded.versions.length > 0 &&
      !loaded.versions.some((v) => v.id === activeVersionId.value)
    ) {
      activeVersionId.value = loaded.versions[0].id
    }
  } catch (err) {
    if (seq !== loadSeq) return
    if (!opts?.background) {
      error.value = err instanceof ApiError ? formatApiError(err, 'media.notices.loadFailed') : t('media.notices.loadFailed')
    }
  }
}

function connectEvents() {
  if (typeof EventSource === 'undefined') return
  eventSource?.close()
  eventSource = new EventSource(`${getBasePath()}/api/v1/events`)
  eventSource.addEventListener('media_updated', (ev) => {
    try {
      const payload = JSON.parse((ev as MessageEvent).data)
      if (payload.media_item_id === route.params.id) {
        void load({ background: true, preserveOrganize: true })
      }
    } catch {
      // ignore
    }
  })
}

async function refreshMetadata() {
  if (!item.value) return
  refreshing.value = true
  error.value = null
  notice.value = null
  try {
    item.value = await apiFetch<MediaItemDetail>(`/api/v1/library/items/${item.value.id}/refresh`, {
      method: 'POST',
    })
    notice.value = t('media.notices.metadataRefreshed')
  } catch (err) {
    error.value = err instanceof ApiError ? formatApiError(err, 'media.notices.refreshFailed') : t('media.notices.refreshFailed')
  } finally {
    refreshing.value = false
  }
}

async function rescanFolder() {
  if (!item.value) return
  rescanning.value = true
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{
      item: MediaItemDetail
      summary: { folders_scanned: number; files_indexed: number; files_pruned: number }
    }>(`/api/v1/library/items/${item.value.id}/rescan`, {
      method: 'POST',
    })
    item.value = res.item
    if (
      res.item.versions.length > 0 &&
      !res.item.versions.some((v) => v.id === activeVersionId.value)
    ) {
      activeVersionId.value = res.item.versions[0].id
    }
    initExpandedSeasons(res.item.seasons)
    const prunedPart =
      res.summary.files_pruned > 0
        ? t('media.notices.rescannedPrunedSuffix', { pruned: res.summary.files_pruned })
        : ''
    notice.value = t('media.notices.rescannedSummary', {
      folders: res.summary.folders_scanned,
      indexed: res.summary.files_indexed,
      pruned: prunedPart,
    })
    if (showOrganize.value) {
      await loadOrganizePreview()
    }
  } catch (err) {
    error.value = err instanceof ApiError ? formatApiError(err, 'media.notices.rescanFailed') : t('media.notices.rescanFailed')
  } finally {
    rescanning.value = false
  }
}

async function saveEdit() {
  if (!item.value) return
  savingEdit.value = true
  error.value = null
  notice.value = null
  try {
    const tags = editTags.value
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)
    item.value = await apiFetch<MediaItemDetail>(`/api/v1/library/items/${item.value.id}`, {
      method: 'PATCH',
      body: JSON.stringify({
        minimum_availability: isMovie.value ? editMinAvail.value : undefined,
        series_type: !isMovie.value ? editSeriesType.value : undefined,
        use_season_folders: !isMovie.value ? editSeasonFolders.value : undefined,
        tags,
      }),
    })
    const target =
      item.value.versions.find((v) => v.id === activeVersionId.value) ?? item.value.versions[0] ?? null
    if (
      target &&
      editQualityProfileId.value !== (target.quality_profile_id ?? '')
    ) {
      item.value = await apiFetch<MediaItemDetail>(
        `/api/v1/library/items/${item.value.id}/versions/${target.id}`,
        {
          method: 'PATCH',
          body: JSON.stringify(buildProfilePatchPayload(target, editQualityProfileId.value)),
        },
      )
    }
    syncEditFieldsFromItem(item.value)
    showEdit.value = false
    notice.value = t('media.notices.settingsUpdated')
  } catch (err) {
    error.value = err instanceof ApiError ? formatApiError(err, 'media.notices.updateFailed') : t('media.notices.updateFailed')
  } finally {
    savingEdit.value = false
  }
}

function openAddVersion() {
  showAddVersion.value = !showAddVersion.value
  if (showAddVersion.value && matchingLibraries.value.length > 0) {
    const usedLibs = new Set(item.value?.versions.map((v) => v.library_id) ?? [])
    const lib = matchingLibraries.value.find((l) => !usedLibs.has(l.id)) ?? matchingLibraries.value[0]
    newVerLibraryId.value = lib.id
    onNewVerLibraryChange()
  }
}

function onNewVerLibraryChange() {
  const lib = matchingLibraries.value.find((l) => l.id === newVerLibraryId.value)
  if (!lib) return
  const rfs = lib.root_folders ?? []
  newVerRootFolderId.value = (rfs.find((r) => r.is_default) ?? rfs[0])?.id ?? ''
  if (lib.default_quality_profile_id) {
    newVerProfileId.value = lib.default_quality_profile_id
  } else {
    const usedProfiles = new Set(item.value?.versions.map((v) => v.quality_profile_id) ?? [])
    const alt = compatibleProfiles.value.find((p) => !usedProfiles.has(p.id))
    newVerProfileId.value = alt?.id ?? compatibleProfiles.value[0]?.id ?? ''
  }
  newVerPreset.value = lib.default_monitor_preset || 'all'
  newVerEdition.value = ''
}

async function submitAddVersion() {
  if (!item.value || !newVerLibraryId.value) return
  addingVersion.value = true
  error.value = null
  notice.value = null
  try {
    item.value = await apiFetch<MediaItemDetail>(`/api/v1/library/items/${item.value.id}/versions`, {
      method: 'POST',
      body: JSON.stringify({
        library_id: newVerLibraryId.value,
        root_folder_id: newVerRootFolderId.value || undefined,
        quality_profile_id: newVerProfileId.value || undefined,
        edition: isMovie.value && newVerEdition.value.trim() ? newVerEdition.value.trim() : undefined,
        monitor_preset: !isMovie.value ? newVerPreset.value : 'all',
        monitored: true,
      }),
    })
    showAddVersion.value = false
    notice.value = t('media.notices.versionAdded')
  } catch (err) {
    error.value = err instanceof ApiError ? formatApiError(err, 'media.notices.versionAddFailed') : t('media.notices.versionAddFailed')
  } finally {
    addingVersion.value = false
  }
}

async function patchVersion(vt: VersionTarget, payload: Record<string, unknown>) {
  if (!item.value) return
  error.value = null
  try {
    item.value = await apiFetch<MediaItemDetail>(
      `/api/v1/library/items/${item.value.id}/versions/${vt.id}`,
      {
        method: 'PATCH',
        body: JSON.stringify(payload),
      },
    )
  } catch (err) {
    error.value = err instanceof ApiError ? formatApiError(err, 'media.notices.versionUpdateFailed') : t('media.notices.versionUpdateFailed')
  }
}

function requestRemoveVersion(vt: VersionTarget) {
  removeVersionError.value = null
  versionToRemove.value = vt
}

async function confirmRemoveVersion() {
  if (!item.value || !versionToRemove.value) return
  const vt = versionToRemove.value
  const dest = backToLibraryPath.value
  removingVersion.value = true
  removeVersionError.value = null
  notice.value = null
  try {
    const updated = await apiFetch<MediaItemDetail | undefined>(
      `/api/v1/library/items/${item.value.id}/versions/${vt.id}`,
      { method: 'DELETE' },
    )
    versionToRemove.value = null
    if (!updated) {
      await router.push(dest)
      return
    }
    item.value = updated
    if (activeVersionId.value === vt.id) {
      activeVersionId.value = updated.versions[0]?.id ?? ''
    }
    notice.value = t('media.notices.versionRemoved', { label: vt.label })
  } catch (err) {
    removeVersionError.value =
      err instanceof ApiError ? formatApiError(err, 'media.notices.versionRemoveFailed') : t('media.notices.versionRemoveFailed')
  } finally {
    removingVersion.value = false
  }
}

async function updateMonitoring(payload: Record<string, unknown>) {
  if (!item.value || !activeVersion.value) return
  error.value = null
  try {
    item.value = await apiFetch<MediaItemDetail>(
      `/api/v1/library/items/${item.value.id}/versions/${activeVersion.value.id}/monitoring`,
      {
        method: 'PUT',
        body: JSON.stringify(payload),
      },
    )
  } catch (err) {
    error.value = err instanceof ApiError ? formatApiError(err, 'media.notices.monitoringUpdateFailed') : t('media.notices.monitoringUpdateFailed')
  }
}

function openDeleteModal() {
  deleteFiles.value = false
  addExclusion.value = false
  deleteConfirmInput.value = ''
  deleteModalError.value = null
  showDeleteModal.value = true
}

async function confirmDeleteMedia() {
  if (!item.value) return
  const dest = backToLibraryPath.value
  deleting.value = true
  deleteModalError.value = null
  try {
    const qs = new URLSearchParams({
      delete_files: String(deleteFiles.value),
      add_exclusion: String(addExclusion.value),
    })
    await apiFetch(`/api/v1/library/items/${item.value.id}?${qs.toString()}`, {
      method: 'DELETE',
    })
    showDeleteModal.value = false
    await router.push(dest)
  } catch (err) {
    deleteModalError.value = err instanceof ApiError ? formatApiError(err, 'media.notices.deleteTitleFailed') : t('media.notices.deleteTitleFailed')
  } finally {
    deleting.value = false
  }
}

async function runAutoSearch(
  vt: VersionTarget,
  opts?: { season?: number; episode?: number; episodeId?: string },
) {
  if (!item.value || autoSearchingKey.value) return
  const key = opts?.episodeId
    ? `ep:${opts.episodeId}`
    : opts?.season !== undefined
      ? `season:${opts.season}`
      : `ver:${vt.id}`
  showSearchMenu.value = false
  autoSearchingKey.value = key
  error.value = null
  notice.value = null
  noticeTone.value = 'success'

  try {
    const res = await apiFetch<AutoSearchResponse>('/api/v1/indexers/auto-search', {
      method: 'POST',
      body: JSON.stringify({
        media_item_id: item.value.id,
        version_target_id: vt.id,
        episode_ids: opts?.episodeId ? [opts.episodeId] : [],
        search_type: isMovie.value ? 'movie' : 'tvsearch',
        season: opts?.season,
        episode: opts?.episode,
        quality_profile_id: vt.quality_profile_id || undefined,
        edition: vt.edition || undefined,
      }),
    })
    if (res.grabbed) {
      noticeTone.value = 'success'
      notice.value = res.message
    } else {
      noticeTone.value = 'info'
      notice.value = res.message || t('media.notices.autoSearchEmpty')
    }
  } catch (err) {
    error.value = err instanceof ApiError ? formatApiError(err, 'media.notices.autoSearchFailed') : t('media.notices.autoSearchFailed')
  } finally {
    autoSearchingKey.value = null
  }
}

async function openInteractiveSearch(
  vt: VersionTarget,
  opts?: { season?: number; episode?: number; episodeId?: string },
) {
  if (!item.value) return
  const seq = ++searchSeq
  showSearchMenu.value = false
  showSearchModal.value = true
  searchTargetVersionId.value = vt.id
  searchTargetEpisodeIds.value = opts?.episodeId ? [opts.episodeId] : []
  searchingReleases.value = true
  searchResp.value = null
  searchModalError.value = null
  releaseFilterText.value = ''
  showAllReleases.value = false
  releaseSort.value = 'best'
  const epSuffix =
    opts?.season !== undefined && opts?.episode !== undefined
      ? ` S${pad2(opts.season)}E${pad2(opts.episode)}`
      : opts?.season !== undefined
        ? ` ${t('media.seasons.seasonNumber', { number: opts.season })}`
        : ''
  const edSuffix = vt.edition ? ` · ${vt.edition}` : ''
  searchContextLabel.value = `${item.value.title}${epSuffix} (${vt.label}${edSuffix})`

  try {
    const resp = await apiFetch<InteractiveSearchResponse>('/api/v1/indexers/search', {
      method: 'POST',
      body: JSON.stringify({
        media_item_id: item.value.id,
        version_target_id: vt.id,
        episode_ids: opts?.episodeId ? [opts.episodeId] : [],
        search_type: isMovie.value ? 'movie' : 'tvsearch',
        season: opts?.season,
        episode: opts?.episode,
        quality_profile_id: vt.quality_profile_id || undefined,
        edition: vt.edition || undefined,
      }),
    })
    if (seq !== searchSeq) return
    searchResp.value = resp
  } catch (err) {
    if (seq !== searchSeq) return
    searchModalError.value =
      err instanceof ApiError ? formatApiError(err, 'media.notices.interactiveSearchFailed') : t('media.notices.interactiveSearchFailed')
  } finally {
    if (seq === searchSeq) {
      searchingReleases.value = false
    }
  }
}

async function grabRelease(rel: ScoredRelease) {
  if (!item.value || grabbingToken.value) return
  if (!rel.release_token && !rel.release.download_url) {
    searchModalError.value = t('media.notices.releaseNoUrl')
    return
  }
  grabbingToken.value = rel.release_token
  searchModalError.value = null
  notice.value = null
  try {
    const res = await apiFetch<{ client_name: string }>('/api/v1/downloads/grab', {
      method: 'POST',
      body: JSON.stringify({
        release_token: rel.release_token,
        protocol: rel.release.protocol,
        download_url: rel.release.download_url,
        title: rel.release.title,
        media_type: item.value.media_type,
        media_item_id: item.value.id,
        version_target_id: searchTargetVersionId.value || activeVersion.value?.id || undefined,
        episode_ids: searchTargetEpisodeIds.value,
        indexer_id: rel.release.indexer_id || undefined,
        indexer_name: rel.release.indexer_name || undefined,
        quality: rel.evaluation?.quality || rel.quality || undefined,
        custom_format_score: rel.evaluation?.custom_format_score ?? undefined,
        size_bytes: rel.release.size_bytes ?? undefined,
      }),
    })
    noticeTone.value = 'success'
    notice.value = t('media.notices.grabSent', { title: rel.release.title, client: res.client_name })
    showSearchModal.value = false
  } catch (err) {
    searchModalError.value = err instanceof ApiError ? formatApiError(err, 'media.notices.grabFailed') : t('media.notices.grabFailed')
  } finally {
    grabbingToken.value = null
  }
}

function formatRelativeFilePath(relativePath: string, folderPath: string): string {
  const normRel = relativePath.replace(/\\/g, '/')
  const folderName = folderPath.replace(/\\/g, '/').replace(/\/+$/, '').split('/').pop()
  if (folderName && normRel.startsWith(`${folderName}/`)) {
    return normRel.slice(folderName.length + 1)
  }
  return normRel
}

function splitTitleForWrap(title: string): string[] {
  return title.split(/(?<=[._])/)
}

function isMissingClientRejection(rel: ScoredRelease): boolean {
  return rel.rejection_reasons.some((r) => r.startsWith('No enabled '))
}

async function searchFixMatch() {
  if (!item.value || !matchQuery.value.trim()) return
  error.value = null
  try {
    matchResults.value = await apiFetch<TmdbResult[]>(
      `/api/v1/library/tmdb/search?media_type=${item.value.media_type}&q=${encodeURIComponent(matchQuery.value.trim())}`,
    )
  } catch (err) {
    error.value = err instanceof ApiError ? formatApiError(err, 'media.notices.tmdbSearchFailed') : t('media.notices.tmdbSearchFailed')
  }
}

async function applyFixMatch(tmdbId: number) {
  if (!item.value) return
  matching.value = true
  error.value = null
  try {
    const previousId = item.value.id
    const updated = await apiFetch<MediaItemDetail>(`/api/v1/library/items/${previousId}/match`, {
      method: 'POST',
      body: JSON.stringify({ tmdb_id: tmdbId }),
    })
    item.value = updated
    showFixMatch.value = false
    matchResults.value = []
    if (updated.id !== previousId) {
      await router.replace(`/media/${updated.id}`)
    }
  } catch (err) {
    error.value = err instanceof ApiError ? formatApiError(err, 'media.notices.fixMatchFailed') : t('media.notices.fixMatchFailed')
  } finally {
    matching.value = false
  }
}

async function toggleOrganize() {
  showOrganize.value = !showOrganize.value
  if (showOrganize.value) {
    showFixMatch.value = false
    showEdit.value = false
    if (item.value) {
      await loadOrganizePreview()
    }
  }
}

function toggleFixMatch() {
  showFixMatch.value = !showFixMatch.value
  if (showFixMatch.value) {
    showOrganize.value = false
    showEdit.value = false
  }
}

function toggleEdit() {
  showEdit.value = !showEdit.value
  if (showEdit.value) {
    showOrganize.value = false
    showFixMatch.value = false
    if (item.value) {
      syncEditFieldsFromItem(item.value)
    }
  }
}

function organizeScopePayload(): Record<string, string> {
  if (!item.value) return {}
  if (organizeScopeMode.value === 'version' && activeVersion.value) {
    return { version_target_id: activeVersion.value.id }
  }
  return { media_item_id: item.value.id }
}

async function setOrganizeScopeMode(mode: 'all' | 'version') {
  if (organizeScopeMode.value === mode) return
  organizeScopeMode.value = mode
  organizeNotice.value = null
  await loadOrganizePreview()
}

async function loadOrganizePreview(opts?: { preserveError?: boolean }) {
  if (!item.value) return
  loadingOrganize.value = true
  if (!opts?.preserveError) {
    error.value = null
  }
  try {
    organizePreview.value = await apiFetch<OrganizePreview>(
      '/api/v1/media-management/organize/preview',
      {
        method: 'POST',
        body: JSON.stringify(organizeScopePayload()),
      },
    )
  } catch (err) {
    error.value = err instanceof ApiError ? formatApiError(err, 'media.notices.organizePreviewFailed') : t('media.notices.organizePreviewFailed')
  } finally {
    loadingOrganize.value = false
  }
}

async function applyOrganize() {
  if (!item.value) return
  applyingOrganize.value = true
  error.value = null
  organizeNotice.value = null
  organizeErrors.value = []
  organizeHasFailures.value = false
  try {
    const res = await apiFetch<{
      renamed: number
      sidecars_moved: number
      skipped: number
      failed: number
      errors: string[]
    }>('/api/v1/media-management/organize/apply', {
      method: 'POST',
      body: JSON.stringify(organizeScopePayload()),
    })
    organizeHasFailures.value = res.failed > 0
    organizeNotice.value = t('media.notices.organizeRenamed', {
      renamed: res.renamed,
      sidecars: res.sidecars_moved > 0 ? t('media.notices.organizeSidecarsSuffix', { count: res.sidecars_moved }) : '',
      failed: res.failed > 0 ? t('media.notices.organizeFailedSuffix', { count: res.failed }) : '',
    })
    if (res.errors.length > 0) {
      organizeErrors.value = res.errors
    }
    await load({ preserveOrganize: true })
    showOrganize.value = true
    await loadOrganizePreview({ preserveError: res.errors.length > 0 })
  } catch (err) {
    organizeHasFailures.value = true
    organizeErrors.value = [err instanceof ApiError ? formatApiError(err, 'media.notices.organizeApplyFailed') : t('media.notices.organizeApplyFailed')]
  } finally {
    applyingOrganize.value = false
  }
}

const versionTabs = computed<PageTabItem<string>[]>(() =>
  (item.value?.versions ?? []).map((v) => ({
    id: v.id,
    label: v.edition ? `${v.label} · ${v.edition}` : v.label,
    icon: Layers,
    count: versionBytes(v) > 0 ? formatSize(versionBytes(v)) : undefined,
  })),
)

const activeVersionTabModel = computed<string>({
  get: () => activeVersion.value?.id ?? '',
  set: (id: string) => {
    activeVersionId.value = id
  },
})

const anyModalOpen = computed(
  () =>
    Boolean(
      fileToMatch.value ||
        fileToDelete.value ||
        versionToRemove.value ||
        showDeleteModal.value ||
        showSearchModal.value,
    ),
)

watch(anyModalOpen, (open) => {
  if (typeof document !== 'undefined') {
    document.body.style.overflow = open ? 'hidden' : ''
  }
})

function onGlobalKeydown(e: KeyboardEvent) {
  if (e.key !== 'Escape') return
  if (showSearchMenu.value) {
    showSearchMenu.value = false
  } else if (fileToMatch.value && !savingFileMatch.value) {
    fileToMatch.value = null
  } else if (fileToDelete.value && !deletingFile.value) {
    fileToDelete.value = null
  } else if (versionToRemove.value && !removingVersion.value) {
    versionToRemove.value = null
  } else if (showDeleteModal.value && !deleting.value) {
    showDeleteModal.value = false
  } else if (showSearchModal.value) {
    showSearchModal.value = false
  }
}

onMounted(() => {
  load()
  connectEvents()
  window.addEventListener('keydown', onGlobalKeydown)
})
onBeforeUnmount(() => {
  eventSource?.close()
  window.removeEventListener('keydown', onGlobalKeydown)
  if (typeof document !== 'undefined') {
    document.body.style.overflow = ''
  }
})
watch(
  () => route.params.id,
  () => {
    showEdit.value = false
    showAddVersion.value = false
    showDeleteModal.value = false
    versionToRemove.value = null
    fileToMatch.value = null
    fileToDelete.value = null
    showSearchModal.value = false
    showSearchMenu.value = false
    notice.value = null
    episodeFilter.value = 'all'
    load()
  },
)
const shell = useShellStore()
watch(
  [() => item.value?.title, locale],
  ([title]) => {
    shell.setTitle(title ?? t('media.pageTitleFallback'))
  },
  { immediate: true },
)
watch(activeVersionId, () => {
  if (showOrganize.value && organizeScopeMode.value === 'version') {
    loadOrganizePreview()
  }
})
</script>

<template>
  <div class="w-full space-y-6">
      <div
        v-if="notice"
        class="rounded-md border p-3 text-sm"
        :class="
          noticeTone === 'info'
            ? 'border-amber-500/40 bg-amber-500/10 text-amber-800 dark:text-amber-300'
            : 'border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300'
        "
      >
        {{ notice }}
      </div>
      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
      >
        {{ error }}
      </div>

      <template v-if="item">
        <!-- Cinematic Backdrop Hero -->
        <section class="relative overflow-hidden rounded-xl border bg-card">
          <div class="pointer-events-none absolute inset-0">
            <img
              v-if="item.backdrop_url"
              :src="item.backdrop_url"
              :alt="t('media.backdropAlt', { title: item.title })"
              class="h-full w-full object-cover object-center opacity-35"
            />
            <div
              v-else
              class="h-full w-full opacity-40"
              style="background: radial-gradient(ellipse at 75% 20%, rgba(217, 119, 6, 0.25), transparent 60%), radial-gradient(ellipse at 20% 70%, rgba(59, 130, 246, 0.16), transparent 60%)"
            />
            <div class="absolute inset-0 bg-gradient-to-t from-background via-background/85 to-background/30" />
          </div>

          <div class="relative z-10 p-4 sm:p-6">
            <div class="mb-5 flex flex-wrap items-center justify-between gap-3">
              <RouterLink
                :to="backToLibraryPath"
                class="inline-flex h-10 sm:h-8 items-center gap-1.5 rounded-md bg-background/50 px-3 text-xs font-medium text-foreground backdrop-blur-xs transition-colors hover:bg-background/80"
              >
                <ArrowLeft class="size-4" />
                {{ t('media.backToLibrary') }}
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
                <div class="flex flex-wrap items-center gap-2 text-xs">
                  <Badge
                    v-if="isSeries && totalRegularEpisodes > 0"
                    variant="secondary"
                    class="bg-emerald-500/15 text-emerald-700 dark:text-emerald-400"
                  >
                    {{ t('media.episodesOnDiskBadge', { onDisk: onDiskRegularEpisodes, total: totalRegularEpisodes }) }}
                  </Badge>
                  <Badge
                    v-else-if="totalFileCount > 0"
                    variant="secondary"
                    class="bg-emerald-500/15 text-emerald-700 dark:text-emerald-400"
                  >
                    {{ t('media.availableVersionsBadge', versionsWithFiles) }}
                  </Badge>
                  <Badge v-else variant="outline" class="text-muted-foreground">
                    {{ t('media.noFilesOnDisk') }}
                  </Badge>
                  <Badge variant="outline" class="uppercase">{{ item.media_type }}</Badge>
                  <Badge v-if="item.content_rating" variant="outline">{{ item.content_rating }}</Badge>
                  <span v-if="formatRuntime(item.runtime_mins)" class="text-muted-foreground">
                    {{ formatRuntime(item.runtime_mins) }}
                  </span>
                </div>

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

                <p v-if="item.overview" class="max-w-4xl text-sm leading-relaxed text-muted-foreground">
                  {{ item.overview }}
                </p>

                <!-- Primary Action Bar -->
                <div class="flex flex-wrap items-center gap-2 pt-1">
                  <Button v-if="canManage" size="sm" variant="outline" class="h-10 sm:h-8" :disabled="refreshing" @click="refreshMetadata">
                    <RefreshCw class="size-3.5" :class="{ 'animate-spin': refreshing }" />
                    {{ t('common.refresh') }}
                  </Button>
                  <Button v-if="canManage" size="sm" variant="outline" class="h-10 sm:h-8" :disabled="rescanning" @click="rescanFolder">
                    <LoaderCircle v-if="rescanning" class="size-3.5 animate-spin" />
                    <FolderSearch v-else class="size-3.5" />
                    {{ rescanning ? t('media.actions.rescanning') : t('media.actions.rescanFolder') }}
                  </Button>
                  <Button v-if="canManage" size="sm" variant="outline" class="h-10 sm:h-8" @click="toggleOrganize">
                    <FolderSync class="size-3.5" />
                    {{ t('media.actions.organizeRename') }}
                  </Button>
                  <Button v-if="canManage" size="sm" variant="outline" class="h-10 sm:h-8" @click="toggleFixMatch">
                    <Wrench class="size-3.5" />
                    {{ t('media.actions.fixMatch') }}
                  </Button>
                  <Button v-if="canManage" size="sm" variant="outline" class="h-10 sm:h-8" @click="toggleEdit">
                    <Pencil class="size-3.5" />
                    {{ t('media.actions.edit') }}
                  </Button>
                  <Button
                    v-if="canDelete"
                    size="sm"
                    variant="outline"
                    class="h-10 sm:h-8 text-destructive hover:text-destructive"
                    @click="openDeleteModal"
                  >
                    <Trash2 class="size-3.5" />
                    {{ t('common.delete') }}
                  </Button>
                </div>
              </div>
            </div>
          </div>
        </section>

        <!-- Edit Settings Drawer -->
        <Card v-if="showEdit">
          <CardHeader class="flex flex-col gap-2.5 sm:flex-row sm:items-start sm:justify-between space-y-0">
            <div class="min-w-0">
              <CardTitle class="text-base">{{ t('media.editDrawer.title') }}</CardTitle>
              <CardDescription>{{ t('media.editDrawer.description') }}</CardDescription>
            </div>
            <Button size="icon" variant="ghost" class="size-10 sm:size-8 shrink-0" :aria-label="t('media.editDrawer.closeAria')" @click="showEdit = false">
              <X class="size-4" />
            </Button>
          </CardHeader>
          <CardContent class="space-y-4">
            <div class="grid gap-3 sm:grid-cols-2">
              <div v-if="activeVersion && compatibleProfiles.length > 0" class="min-w-0 space-y-1">
                <Label for="edit-quality-profile" class="text-xs">{{ t('media.versions.qualityProfileLabel') }}</Label>
                <select
                  id="edit-quality-profile"
                  v-model="editQualityProfileId"
                  class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-2 text-base sm:text-sm"
                >
                  <option value="">{{ t('media.versions.noProfileOption') }}</option>
                  <option v-for="p in compatibleProfiles" :key="p.id" :value="p.id">
                    {{ p.name }}
                  </option>
                </select>
              </div>
              <div v-if="isMovie" class="min-w-0 space-y-1">
                <Label for="edit-min-avail" class="text-xs">{{ t('media.editDrawer.minAvailability') }}</Label>
                <select
                  id="edit-min-avail"
                  v-model="editMinAvail"
                  class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-2 text-base sm:text-sm"
                >
                  <option v-for="opt in MINIMUM_AVAILABILITY_OPTIONS" :key="opt.value" :value="opt.value">
                    {{ opt.label }}
                  </option>
                </select>
              </div>
              <template v-else>
                <div class="min-w-0 space-y-1">
                  <Label for="edit-series-type" class="text-xs">{{ t('media.editDrawer.seriesType') }}</Label>
                  <select
                    id="edit-series-type"
                    v-model="editSeriesType"
                    class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-2 text-base sm:text-sm"
                  >
                    <option v-for="opt in SERIES_TYPE_OPTIONS" :key="opt.value" :value="opt.value">
                      {{ opt.label }}
                    </option>
                  </select>
                </div>
                <div class="flex items-end pb-1">
                  <label class="flex min-h-10 sm:min-h-0 items-center gap-2 text-sm cursor-pointer">
                    <input v-model="editSeasonFolders" type="checkbox" class="accent-primary" />
                    {{ t('media.editDrawer.useSeasonFolders') }}
                  </label>
                </div>
              </template>
              <div class="min-w-0 space-y-1 sm:col-span-2">
                <Label for="edit-tags" class="text-xs">{{ t('media.editDrawer.tagsLabel') }}</Label>
                <Input id="edit-tags" v-model="editTags" class="h-10 sm:h-9 text-base sm:text-sm" :placeholder="t('media.editDrawer.tagsPlaceholder')" />
              </div>
            </div>
            <div class="flex justify-end gap-2">
              <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="showEdit = false">{{ t('common.cancel') }}</Button>
              <Button size="sm" class="h-10 sm:h-8" :disabled="savingEdit" @click="saveEdit">
                {{ savingEdit ? t('common.saving') : t('common.saveChanges') }}
              </Button>
            </div>
          </CardContent>
        </Card>

        <!-- Organize / Rename Drawer -->
        <Card v-if="showOrganize">
          <CardHeader class="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between space-y-0">
            <div class="min-w-0">
              <CardTitle class="text-base">{{ t('media.organizeDrawer.title') }}</CardTitle>
              <CardDescription>
                {{ t('media.organizeDrawer.description') }}
              </CardDescription>
            </div>
            <div class="flex flex-wrap items-center gap-2 shrink-0">
              <div
                v-if="item.versions.length > 1"
                class="flex items-center gap-0.5 rounded-md border bg-muted/40 p-0.5 text-[11px]"
              >
                <button
                  type="button"
                  class="rounded px-2 py-1 transition-colors cursor-pointer"
                  :class="
                    organizeScopeMode === 'all'
                      ? 'bg-primary text-primary-foreground font-medium'
                      : 'text-muted-foreground hover:text-foreground'
                  "
                  @click="setOrganizeScopeMode('all')"
                >
                  {{ t('media.organizeDrawer.allVersions', { count: item.versions.length }) }}
                </button>
                <button
                  type="button"
                  class="rounded px-2 py-1 transition-colors cursor-pointer"
                  :class="
                    organizeScopeMode === 'version'
                      ? 'bg-primary text-primary-foreground font-medium'
                      : 'text-muted-foreground hover:text-foreground'
                  "
                  @click="setOrganizeScopeMode('version')"
                >
                  {{ activeVersion?.label ?? t('media.organizeDrawer.activeVersionFallback') }}
                </button>
              </div>
              <Button
                v-if="organizePreview && organizePreview.changes_count > 0"
                size="sm"
                :disabled="applyingOrganize"
                @click="applyOrganize"
              >
                {{ applyingOrganize ? t('media.organizeDrawer.renaming') : t('media.organizeDrawer.renameCount', { count: organizePreview.changes_count }) }}
              </Button>
              <Button size="icon" variant="ghost" :aria-label="t('media.organizeDrawer.closeAria')" @click="showOrganize = false">
                <X class="size-4" />
              </Button>
            </div>
          </CardHeader>
          <CardContent class="space-y-3 text-xs">
            <div
              v-if="organizeNotice"
              class="rounded-md border p-2.5"
              :class="
                organizeHasFailures
                  ? 'border-amber-500/40 bg-amber-500/10 text-amber-200'
                  : 'border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300'
              "
            >
              {{ organizeNotice }}
            </div>
            <div
              v-if="organizeErrors.length > 0"
              class="space-y-1 rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-destructive"
            >
              <p v-for="(msg, idx) in organizeErrors" :key="idx">{{ msg }}</p>
            </div>
            <p v-if="loadingOrganize" class="text-muted-foreground">{{ t('media.organizeDrawer.calculating') }}</p>
            <template v-else-if="organizePreview">
              <div
                v-if="organizePreview.warnings && organizePreview.warnings.length > 0"
                class="rounded-md border border-amber-500/40 bg-amber-500/10 p-2.5 text-amber-200"
              >
                <p v-for="(w, idx) in organizePreview.warnings" :key="idx">{{ w }}</p>
              </div>
              <div
                v-if="organizePreview.items.filter((p) => p.status !== 'unchanged').length > 0"
                class="divide-y rounded-md border"
              >
                <div
                  v-for="plan in organizePreview.items.filter((p) => p.status !== 'unchanged')"
                  :key="plan.media_file_id"
                  class="space-y-1 p-2.5"
                >
                  <div class="flex flex-wrap items-center justify-between gap-2">
                    <div class="flex min-w-0 items-center gap-1.5">
                      <Badge
                        v-if="item.versions.length > 1"
                        variant="outline"
                        class="shrink-0 text-[10px]"
                      >
                        {{ plan.version_label }}
                      </Badge>
                      <span class="font-mono text-[11px] text-muted-foreground break-all">
                        {{ plan.current_relative_path }}
                      </span>
                    </div>
                    <div class="flex shrink-0 items-center gap-1.5">
                      <Badge
                        v-if="plan.disambiguated"
                        variant="outline"
                        class="border-amber-500/40 bg-amber-500/10 text-[10px] text-amber-700 dark:text-amber-300"
                      >
                        {{ t('media.organizeDrawer.autoDisambiguated') }}
                      </Badge>
                      <Badge
                        :variant="plan.status === 'ready' ? 'success' : 'destructive'"
                        class="text-[10px] uppercase"
                      >
                        {{ plan.status }}
                      </Badge>
                    </div>
                  </div>
                  <div class="flex items-start gap-1.5 font-mono text-[11px] text-emerald-700 dark:text-emerald-300 break-all">
                    <ArrowRight class="mt-0.5 size-3 shrink-0" />
                    <span>{{ plan.target_relative_path }}</span>
                  </div>
                  <div v-if="plan.sidecars.length > 0" class="text-[11px] text-muted-foreground">
                    {{ t('media.organizeDrawer.sidecarsCount', { count: plan.sidecars.length }) }}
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
              <p v-else-if="organizePreview.total_files === 0" class="text-muted-foreground">
                {{ organizeScopeMode === 'version' ? t('media.organizeDrawer.noFilesVersion') : t('media.organizeDrawer.noFilesTitle') }}
              </p>
              <p v-else class="text-muted-foreground">
                {{ t('media.organizeDrawer.allMatch', { count: organizePreview.total_files }) }}
              </p>
            </template>
          </CardContent>
        </Card>

        <!-- Fix Match Drawer -->
        <Card v-if="showFixMatch">
          <CardHeader class="flex flex-col gap-2.5 sm:flex-row sm:items-start sm:justify-between space-y-0">
            <div class="min-w-0">
              <CardTitle class="text-base">{{ t('media.fixMatchDrawer.title') }}</CardTitle>
              <CardDescription>{{ t('media.fixMatchDrawer.description') }}</CardDescription>
            </div>
            <Button size="icon" variant="ghost" class="size-10 sm:size-8 shrink-0" :aria-label="t('media.fixMatchDrawer.closeAria')" @click="showFixMatch = false">
              <X class="size-4" />
            </Button>
          </CardHeader>
          <CardContent class="space-y-3">
            <div class="flex flex-col sm:flex-row gap-2">
              <Input v-model="matchQuery" class="h-10 sm:h-9 flex-1 text-base sm:text-sm" :placeholder="t('media.fixMatchDrawer.searchPlaceholder')" :aria-label="t('media.fixMatchDrawer.searchAria')" @keyup.enter="searchFixMatch" />
              <Button size="sm" class="h-10 sm:h-9 shrink-0" @click="searchFixMatch">
                <Search class="size-3.5" />
                {{ t('media.fixMatchDrawer.searchButton') }}
              </Button>
            </div>
            <div v-if="matchResults.length > 0" class="divide-y rounded-md border text-sm">
              <div
                v-for="r in matchResults.slice(0, 6)"
                :key="r.tmdb_id"
                class="flex items-center justify-between gap-3 px-3 py-2"
              >
                <div class="min-w-0 flex-1">
                  <span class="font-medium break-words">{{ r.title }}</span>
                  <span v-if="r.year" class="ml-1.5 text-xs text-muted-foreground">({{ r.year }})</span>
                  <span class="ml-2 font-mono text-xs text-muted-foreground">#{{ r.tmdb_id }}</span>
                </div>
                <Button size="sm" variant="outline" class="h-10 sm:h-8 shrink-0" :disabled="matching" @click="applyFixMatch(r.tmdb_id)">
                  <Check class="size-3.5" />
                  {{ t('media.fixMatchDrawer.selectButton') }}
                </Button>
              </div>
            </div>
          </CardContent>
        </Card>

        <!-- Main Content + Right Metadata Rail -->
        <div class="grid gap-6 lg:grid-cols-[1fr_280px] xl:grid-cols-[1fr_320px]">
          <div class="min-w-0 space-y-6">
            <AnimeMetadataPanel
              v-if="item.media_type === 'anime' || item.series_type === 'anime'"
              :media-item-id="item.id"
              :tmdb-id="item.tmdb_id"
              :anilist-id="item.anilist_id ?? null"
              :anidb-id="item.anidb_id ?? null"
              :mal-id="item.mal_id ?? null"
              :episode-ordering="item.episode_ordering ?? 'tmdb_aired'"
              :tmdb-episode-group-id="item.tmdb_episode_group_id ?? null"
              :aliases="item.aliases ?? []"
              :can-manage="canManage"
              @updated="load({ background: true })"
            />
            <!-- Version Target Switcher + Active Version Files -->
            <section class="space-y-3">
              <PageTabs
                v-model="activeVersionTabModel"
                :tabs="versionTabs"
                :aria-label="t('media.versions.tabsAria')"
              >
                <template v-if="canManage" #actions>
                  <Button size="sm" variant="outline" class="h-10 sm:h-8 text-xs shrink-0" @click="openAddVersion">
                    <Plus class="size-3.5" />
                    {{ t('media.versions.addVersion') }}
                  </Button>
                </template>
              </PageTabs>

              <!-- Add Version Drawer -->
              <Card v-if="showAddVersion">
                <CardHeader class="flex flex-col gap-2.5 sm:flex-row sm:items-start sm:justify-between space-y-0 py-3">
                  <div class="min-w-0">
                    <CardTitle class="text-sm">{{ t('media.versions.addDrawerTitle') }}</CardTitle>
                    <CardDescription>
                      {{ t('media.versions.addDrawerDescription') }}
                    </CardDescription>
                  </div>
                  <Button size="icon" variant="ghost" class="size-10 sm:size-8 shrink-0" :aria-label="t('media.versions.closeAddAria')" @click="showAddVersion = false">
                    <X class="size-4" />
                  </Button>
                </CardHeader>
                <CardContent class="space-y-3">
                  <div class="grid gap-3 sm:grid-cols-2">
                    <div class="min-w-0 space-y-1">
                      <Label for="add-ver-lib" class="text-xs">{{ t('media.versions.libraryLabel') }}</Label>
                      <select
                        id="add-ver-lib"
                        v-model="newVerLibraryId"
                        class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-2 text-base sm:text-sm"
                        @change="onNewVerLibraryChange"
                      >
                        <option v-for="lib in matchingLibraries" :key="lib.id" :value="lib.id">
                          {{ lib.default_quality_profile_name ? `${lib.name} (${lib.default_quality_profile_name})` : lib.name }}
                        </option>
                      </select>
                    </div>
                    <div class="min-w-0 space-y-1">
                      <Label for="add-ver-prof" class="text-xs">{{ t('media.versions.qualityProfileLabel') }}</Label>
                      <select
                        id="add-ver-prof"
                        v-model="newVerProfileId"
                        class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-2 text-base sm:text-sm"
                      >
                        <option v-for="p in compatibleProfiles" :key="p.id" :value="p.id">
                          {{ p.name }}
                        </option>
                      </select>
                    </div>
                    <div v-if="newVerRootFolders.length !== 1" class="min-w-0 space-y-1 sm:col-span-2">
                      <Label for="add-ver-rf" class="text-xs">{{ t('media.versions.rootFolderLabel') }}</Label>
                      <select
                        id="add-ver-rf"
                        v-model="newVerRootFolderId"
                        class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-2 font-mono text-base sm:text-xs"
                      >
                        <option v-for="rf in newVerRootFolders" :key="rf.id" :value="rf.id">
                          {{ rf.path }}
                        </option>
                      </select>
                    </div>
                    <div v-if="isMovie" class="min-w-0 space-y-1.5 sm:col-span-2">
                      <div class="flex flex-wrap items-center justify-between gap-2">
                        <Label for="add-ver-ed" class="text-xs">{{ t('media.versions.editionLabel') }}</Label>
                        <div class="flex flex-wrap gap-1">
                          <button
                            v-for="preset in EDITION_PRESETS"
                            :key="preset"
                            type="button"
                            class="min-h-9 sm:min-h-6 rounded border px-2.5 sm:px-2 py-1 sm:py-0.5 text-xs sm:text-[11px] transition-colors cursor-pointer"
                            :class="
                              newVerEdition === preset
                                ? 'border-primary bg-primary text-primary-foreground'
                                : 'bg-background text-muted-foreground hover:text-foreground'
                            "
                            @click="newVerEdition = newVerEdition === preset ? '' : preset"
                          >
                            {{ preset }}
                          </button>
                        </div>
                      </div>
                      <Input id="add-ver-ed" v-model="newVerEdition" class="h-10 sm:h-9 text-base sm:text-sm" :placeholder="t('media.versions.editionPlaceholder')" />
                      <p
                        v-if="item.versions.some((v) => v.root_folder_id === newVerRootFolderId)"
                        class="rounded-md border border-amber-500/30 bg-amber-500/10 px-2.5 py-1.5 text-[11px] text-amber-800 dark:text-amber-300"
                      >
                        {{ t('media.versions.sharedRootWarningPrefix') }}
                        <code class="font-mono">{Quality Full}</code> {{ t('media.versions.sharedRootWarningOr') }} <code class="font-mono">{edition-{Edition}}</code>{{ t('media.versions.sharedRootWarningSuffix') }}
                      </p>
                    </div>
                    <div v-else class="min-w-0 space-y-1 sm:col-span-2">
                      <Label for="add-ver-preset" class="text-xs">{{ t('media.versions.monitorPresetLabel') }}</Label>
                      <select
                        id="add-ver-preset"
                        v-model="newVerPreset"
                        class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-2 text-base sm:text-sm"
                      >
                        <option v-for="opt in MONITOR_PRESET_OPTIONS" :key="opt.value" :value="opt.value">
                          {{ opt.label }}
                        </option>
                      </select>
                    </div>
                  </div>
                  <div class="flex justify-end gap-2">
                    <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="showAddVersion = false">{{ t('common.cancel') }}</Button>
                    <Button size="sm" class="h-10 sm:h-8" :disabled="addingVersion" @click="submitAddVersion">
                      {{ addingVersion ? t('media.versions.adding') : t('media.versions.addSubmit') }}
                    </Button>
                  </div>
                </CardContent>
              </Card>

              <Card v-if="activeVersion">
                <CardHeader class="space-y-1 p-4 sm:p-6">
                  <div class="flex flex-wrap items-center justify-between gap-2">
                    <CardTitle class="flex flex-wrap items-center gap-2 text-base">
                      <button
                        v-if="canManage"
                        type="button"
                        class="inline-flex size-10 sm:size-7 -ml-2 sm:-ml-1 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground cursor-pointer"
                        :title="activeVersion.monitored ? t('media.versions.monitoredTitle') : t('media.versions.unmonitoredTitle')"
                        :aria-label="activeVersion.monitored ? t('media.versions.unmonitorAria') : t('media.versions.monitorAria')"
                        @click="patchVersion(activeVersion, { monitored: !activeVersion.monitored })"
                      >
                        <BookmarkCheck v-if="activeVersion.monitored" class="size-4 text-emerald-600 dark:text-emerald-400" />
                        <Bookmark v-else class="size-4 opacity-50" />
                      </button>
                      <span>{{ activeVersion.label }}</span>
                      <Badge v-if="activeVersion.edition" variant="outline">
                        {{ activeVersion.edition }}
                      </Badge>
                      <Badge
                        :variant="activeVersion.monitored ? 'secondary' : 'outline'"
                        class="text-[10px]"
                        :class="activeVersion.monitored ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
                      >
                        {{ activeVersion.monitored ? t('library.monitored') : t('library.unmonitored') }}
                      </Badge>
                      <Badge
                        v-if="activeVersion.files.length === 0"
                        variant="outline"
                        class="text-[10px]"
                      >
                        {{ t('library.missing') }}
                      </Badge>
                      <Badge
                        v-else-if="activeVersion.quality_profile_id && activeVersion.cutoff_met !== undefined"
                        :variant="activeVersion.cutoff_met ? 'success' : activeVersion.monitored ? 'secondary' : 'outline'"
                        class="text-[10px]"
                        :class="!activeVersion.cutoff_met && !activeVersion.monitored ? 'text-muted-foreground' : ''"
                      >
                        {{
                          activeVersion.cutoff_met
                            ? t('media.versions.cutoffMet')
                            : activeVersion.monitored
                              ? t('media.versions.upgradeWanted')
                              : t('media.versions.belowCutoff')
                        }}
                      </Badge>
                    </CardTitle>

                    <div class="flex flex-wrap items-center gap-2">
                      <select
                        v-if="canManage && compatibleProfiles.length > 0"
                        :value="activeVersion.quality_profile_id ?? ''"
                        class="h-10 sm:h-8 max-w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                        :title="t('media.versions.qualityProfileLabel')"
                        :aria-label="t('media.versions.qualityProfileLabel')"
                        @change="patchVersion(activeVersion, buildProfilePatchPayload(activeVersion, ($event.target as HTMLSelectElement).value))"
                      >
                        <option value="">{{ t('media.versions.noProfileOption') }}</option>
                        <option v-for="p in compatibleProfiles" :key="p.id" :value="p.id">
                          {{ p.name }}
                        </option>
                      </select>
                      <Badge v-else-if="activeVersion.quality_profile_name" variant="secondary" class="text-[10px]">
                        {{ activeVersion.quality_profile_name }}
                      </Badge>
                      <div v-if="canQueueManage" class="relative">
                        <Button
                          size="sm"
                          variant="outline"
                          class="h-10 sm:h-8 text-xs"
                          :disabled="autoSearching"
                          @click="showSearchMenu = !showSearchMenu"
                        >
                          <LoaderCircle
                            v-if="autoSearchingKey === `ver:${activeVersion.id}`"
                            class="size-3.5 animate-spin"
                          />
                          <Search v-else class="size-3.5" />
                          {{ autoSearchingKey === `ver:${activeVersion.id}` ? t('search.searching') : t('media.versions.searchButton') }}
                          <ChevronDown class="size-3 opacity-70" />
                        </Button>
                        <div
                          v-if="showSearchMenu"
                          class="fixed inset-0 z-30"
                          @click="showSearchMenu = false"
                        />
                        <div
                          v-if="showSearchMenu"
                          class="absolute left-0 sm:left-auto sm:right-0 top-full z-40 mt-1.5 w-56 overflow-hidden rounded-lg border bg-popover p-1 text-popover-foreground shadow-xl"
                        >
                          <button
                            type="button"
                            class="flex w-full items-start gap-2.5 rounded-md px-2.5 py-2 text-left text-xs transition-colors hover:bg-accent cursor-pointer"
                            @click="runAutoSearch(activeVersion)"
                          >
                            <Zap class="mt-0.5 size-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
                            <div>
                              <div class="font-medium">{{ t('media.versions.autoSearchTitle') }}</div>
                              <div class="text-[11px] text-muted-foreground">
                                {{ t('media.versions.autoSearchDescription') }}
                              </div>
                            </div>
                          </button>
                          <button
                            type="button"
                            class="flex w-full items-start gap-2.5 rounded-md px-2.5 py-2 text-left text-xs transition-colors hover:bg-accent cursor-pointer"
                            @click="openInteractiveSearch(activeVersion)"
                          >
                            <Search class="mt-0.5 size-3.5 shrink-0 text-primary" />
                            <div>
                              <div class="font-medium">{{ t('media.versions.interactiveSearchTitle') }}</div>
                              <div class="text-[11px] text-muted-foreground">
                                {{ t('media.versions.interactiveSearchDescription') }}
                              </div>
                            </div>
                          </button>
                        </div>
                      </div>
                      <Button
                        v-else
                        size="sm"
                        variant="outline"
                        class="h-10 sm:h-8 text-xs"
                        @click="openInteractiveSearch(activeVersion)"
                      >
                        <Search class="size-3.5" />
                        {{ t('media.versions.interactiveSearchTitle') }}
                      </Button>
                      <Button
                        v-if="canManage && item.versions.length > 1"
                        size="icon"
                        variant="ghost"
                        class="size-10 sm:size-8"
                        :title="t('media.versions.removeVersionAria')"
                        :aria-label="t('media.versions.removeVersionAria')"
                        @click="requestRemoveVersion(activeVersion)"
                      >
                        <Trash2 class="size-3.5 text-destructive" />
                      </Button>
                      <span class="text-xs text-muted-foreground">
                        {{ t('media.versions.fileCount', activeVersion.files.length) }}
                      </span>
                    </div>
                  </div>
                  <CardDescription class="font-mono text-xs break-all">
                    {{ activeVersion.folder_path }}
                  </CardDescription>
                </CardHeader>

                <CardContent v-if="!isSeries || unmatchedSeriesFiles.length > 0" class="divide-y text-xs">
                  <p v-if="isSeries" class="pb-2 text-[11px] font-medium text-muted-foreground">
                    {{ t('media.versions.unmatchedFiles', { count: unmatchedSeriesFiles.length }) }}
                  </p>
                  <div class="space-y-2.5">
                    <div
                      v-for="f in isSeries ? unmatchedSeriesFiles : activeVersion.files"
                      :key="f.id"
                      class="rounded-lg border border-l-4 border-l-emerald-500 bg-card/70 p-3.5 space-y-2.5"
                    >
                      <!-- Row 1: Filename on top + Right-aligned CF / Size / Actions -->
                      <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
                        <div class="min-w-0 flex-1 space-y-0.5">
                          <div class="flex items-start sm:items-center gap-2 font-mono text-xs text-foreground">
                            <FileVideoCamera class="mt-0.5 sm:mt-0 size-4 shrink-0 text-muted-foreground" />
                            <span
                              class="break-all sm:truncate font-medium"
                              :title="f.relative_path"
                            >
                              {{ formatRelativeFilePath(f.relative_path, activeVersion.folder_path) }}
                            </span>
                          </div>
                          <div
                            v-if="f.original_filename && originalFilenameDiffers(f)"
                            class="min-w-0 pl-6 text-[11px] text-muted-foreground"
                          >
                            {{ t('media.versions.originalLabel') }} <span class="font-mono break-all">{{ f.original_filename }}</span>
                          </div>
                        </div>

                        <div class="flex shrink-0 items-center justify-between gap-2 sm:justify-end tabular-nums">
                          <div class="flex items-center gap-2">
                            <Badge
                              v-if="f.custom_format_score != null"
                              variant="outline"
                              class="text-[11px] font-semibold"
                              :class="
                                f.custom_format_score > 0
                                  ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-400'
                                  : f.custom_format_score < 0
                                    ? 'border-destructive/40 bg-destructive/10 text-destructive'
                                    : ''
                              "
                            >
                              CF {{ f.custom_format_score > 0 ? `+${f.custom_format_score}` : f.custom_format_score }}
                            </Badge>
                            <span class="font-mono text-xs font-semibold text-foreground">
                              {{ formatSize(f.size_bytes) }}
                            </span>
                          </div>
                          <div class="flex items-center gap-1">
                            <Button
                              v-if="isSeries && canManage && hasAnyEpisodes"
                              size="sm"
                              variant="outline"
                              class="h-9 sm:h-7 px-2 text-xs"
                              @click="openMatchFile(f)"
                            >
                              <Link2 class="size-3.5" />
                              {{ t('media.versions.matchButton') }}
                            </Button>
                            <Button
                              v-if="canDelete"
                              size="icon"
                              variant="ghost"
                              class="size-10 sm:size-7 text-destructive hover:text-destructive"
                              :aria-label="t('media.versions.deleteFileAria')"
                              :title="t('media.versions.deleteFileAria')"
                              @click="openDeleteFile(f)"
                            >
                              <Trash2 class="size-4 sm:size-3.5" />
                            </Button>
                          </div>
                        </div>
                      </div>

                      <!-- Row 2: Spec badges cleanly below filename -->
                      <div class="flex flex-wrap items-center gap-1.5 sm:pl-6">
                        <Badge
                          v-if="fileQualityLabel(f)"
                          variant="secondary"
                          class="bg-emerald-500/15 text-emerald-700 dark:text-emerald-400 font-semibold"
                        >
                          {{ fileQualityLabel(f) }}
                        </Badge>
                        <Badge
                          v-if="f.hdr_format"
                          variant="secondary"
                          class="bg-sky-500/15 text-sky-700 dark:text-sky-400"
                        >
                          {{ f.hdr_format }}
                        </Badge>
                        <Badge
                          v-if="f.edition"
                          variant="outline"
                          class="border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-400"
                        >
                          {{ f.edition }}
                        </Badge>
                        <Badge v-if="f.video_codec" variant="outline">{{ f.video_codec }}</Badge>
                        <Badge v-if="f.audio_codec" variant="outline">
                          {{ f.audio_codec }}{{ f.audio_channels ? ` ${f.audio_channels}` : '' }}
                        </Badge>
                        <Badge v-if="f.release_group" variant="secondary" class="font-mono">
                          -{{ f.release_group }}
                        </Badge>
                      </div>
                    </div>
                  </div>

                  <p v-if="!isSeries && activeVersion.files.length === 0" class="py-4 text-muted-foreground">
                    {{ t('media.versions.noFilesForVersion') }}
                  </p>
                </CardContent>
              </Card>
            </section>

            <!-- Collapsible Seasons & Episodes (TV / Anime) -->
            <section v-if="item.seasons.length > 0" class="space-y-3">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <h2 class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
                  {{ t('media.seasons.heading') }}
                </h2>
                <div class="flex flex-wrap items-center gap-2">
                  <select
                    v-if="canManage && activeVersion"
                    :value="activeVersion.monitor_preset || 'all'"
                    class="h-10 sm:h-8 max-w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                    :title="t('media.versions.monitorPresetLabel')"
                    :aria-label="t('media.versions.monitorPresetLabel')"
                    @change="updateMonitoring({ preset: ($event.target as HTMLSelectElement).value })"
                  >
                    <option v-for="opt in MONITOR_PRESET_OPTIONS" :key="opt.value" :value="opt.value">
                      {{ opt.label }}
                    </option>
                  </select>
                  <div class="flex items-center gap-1 rounded-md border bg-card p-0.5 text-xs">
                    <button
                      type="button"
                      class="min-h-9 sm:min-h-7 rounded px-2.5 sm:px-2 py-1 transition-colors cursor-pointer"
                      :class="episodeFilter === 'all' ? 'bg-primary text-primary-foreground font-medium' : 'text-muted-foreground hover:text-foreground'"
                      @click="episodeFilter = 'all'"
                    >
                      {{ t('common.all') }}
                    </button>
                    <button
                      type="button"
                      class="min-h-9 sm:min-h-7 rounded px-2.5 sm:px-2 py-1 transition-colors cursor-pointer"
                      :class="episodeFilter === 'missing' ? 'bg-primary text-primary-foreground font-medium' : 'text-muted-foreground hover:text-foreground'"
                      @click="episodeFilter = 'missing'"
                    >
                      {{ t('library.missing') }}
                    </button>
                    <button
                      type="button"
                      class="min-h-9 sm:min-h-7 rounded px-2.5 sm:px-2 py-1 transition-colors cursor-pointer"
                      :class="episodeFilter === 'on_disk' ? 'bg-primary text-primary-foreground font-medium' : 'text-muted-foreground hover:text-foreground'"
                      @click="episodeFilter = 'on_disk'"
                    >
                      {{ t('media.seasons.filterOnDisk') }}
                    </button>
                  </div>
                </div>
              </div>

              <Card v-for="s in sortedSeasons" :key="s.id">
                <CardHeader class="p-4 sm:px-6 sm:py-3">
                  <div class="flex flex-wrap items-center justify-between gap-2">
                    <div class="flex min-w-0 flex-1 items-center gap-1.5">
                      <button
                        v-if="canManage && activeVersion"
                        type="button"
                        class="inline-flex size-10 sm:size-7 shrink-0 -ml-2 sm:-ml-1 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground cursor-pointer"
                        :title="seasonAllMonitored(s) ? t('media.seasons.unmonitorSeasonTitle') : t('media.seasons.monitorSeasonTitle')"
                        :aria-label="seasonAllMonitored(s) ? t('media.seasons.unmonitorSeasonAria', { number: s.season_number }) : t('media.seasons.monitorSeasonAria', { number: s.season_number })"
                        @click.stop="updateMonitoring({ season_number: s.season_number, monitored: !seasonAllMonitored(s) })"
                      >
                        <BookmarkCheck v-if="seasonAllMonitored(s)" class="size-4 text-emerald-600 dark:text-emerald-400" />
                        <Bookmark v-else class="size-4 opacity-50" />
                      </button>
                      <button
                        type="button"
                        class="flex min-w-0 flex-1 items-center gap-1.5 text-left font-semibold text-base hover:text-primary cursor-pointer"
                        @click="toggleSeason(s.id)"
                      >
                        <ChevronDown v-if="expandedSeasons[s.id]" class="size-4 shrink-0 text-muted-foreground" />
                        <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
                        <span class="truncate">{{ s.name || (s.season_number === 0 ? t('media.seasons.specials') : t('media.seasons.seasonNumber', { number: s.season_number })) }}</span>
                      </button>
                    </div>
                    <div class="flex items-center gap-1.5 shrink-0">
                      <Badge variant="secondary" class="text-xs">
                        {{ t('media.seasons.onDiskRatio', { onDisk: s.episodes.filter((e) => episodeHasFile(e)).length, total: s.episodes.length }) }}
                      </Badge>
                      <Button
                        v-if="canQueueManage && activeVersion"
                        size="icon"
                        variant="ghost"
                        class="size-10 sm:size-7"
                        :title="t('media.seasons.autoSearchTarget', { target: s.season_number === 0 ? t('media.seasons.specials') : t('media.seasons.seasonNumber', { number: s.season_number }) })"
                        :aria-label="t('media.seasons.autoSearchTarget', { target: s.season_number === 0 ? t('media.seasons.specials') : t('media.seasons.seasonNumber', { number: s.season_number }) })"
                        :disabled="autoSearching"
                        @click.stop="runAutoSearch(activeVersion, { season: s.season_number })"
                      >
                        <LoaderCircle
                          v-if="autoSearchingKey === `season:${s.season_number}`"
                          class="size-3.5 animate-spin text-amber-600 dark:text-amber-400"
                        />
                        <Zap v-else class="size-3.5 text-amber-600 dark:text-amber-400" />
                      </Button>
                      <Button
                        v-if="activeVersion"
                        size="icon"
                        variant="ghost"
                        class="size-10 sm:size-7"
                        :title="t('media.seasons.interactiveSearchTarget', { target: s.season_number === 0 ? t('media.seasons.specials') : t('media.seasons.seasonNumber', { number: s.season_number }) })"
                        :aria-label="t('media.seasons.interactiveSearchTarget', { target: s.season_number === 0 ? t('media.seasons.specials') : t('media.seasons.seasonNumber', { number: s.season_number }) })"
                        @click.stop="openInteractiveSearch(activeVersion, { season: s.season_number })"
                      >
                        <Search class="size-3.5" />
                      </Button>
                    </div>
                  </div>
                </CardHeader>
                <CardContent v-if="expandedSeasons[s.id]" class="divide-y p-0 text-xs">
                  <div
                    v-for="ep in filteredEpisodesForSeason(s)"
                    :key="ep.id"
                    class="border-l-4 px-3.5 py-3 sm:px-5 sm:py-2.5 transition-colors hover:bg-muted/30"
                    :class="
                      episodeHasFile(ep)
                        ? 'border-l-emerald-500'
                        : isEpisodeUpcoming(ep)
                          ? 'border-l-sky-500'
                          : 'border-l-amber-500'
                    "
                  >
                    <div class="flex flex-col gap-2.5 sm:flex-row sm:items-center sm:justify-between">
                      <!-- Left: Bookmark + Code + Title + Spec Strip / Status -->
                      <div class="flex min-w-0 flex-1 items-start gap-2">
                        <button
                          v-if="canManage && activeVersion"
                          type="button"
                          class="-ml-1.5 inline-flex size-9 sm:size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground cursor-pointer"
                          :aria-label="
                            (epStatusForActive(ep)?.monitored ?? true)
                              ? t('media.seasons.unmonitorEpisodeAria', { code: `S${pad2(ep.season_number)}E${pad2(ep.episode_number)}` })
                              : t('media.seasons.monitorEpisodeAria', { code: `S${pad2(ep.season_number)}E${pad2(ep.episode_number)}` })
                          "
                          @click="updateMonitoring({ episode_ids: [ep.id], monitored: !(epStatusForActive(ep)?.monitored ?? true) })"
                        >
                          <BookmarkCheck
                            v-if="epStatusForActive(ep)?.monitored ?? true"
                            class="size-4 text-emerald-600 dark:text-emerald-400"
                          />
                          <Bookmark v-else class="size-4 opacity-40" />
                        </button>

                        <div class="min-w-0 flex-1 space-y-1">
                          <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
                            <span class="font-mono text-xs font-semibold text-muted-foreground tabular-nums shrink-0">
                              S{{ pad2(ep.season_number) }}E{{ pad2(ep.episode_number) }}
                            </span>
                            <span class="font-semibold text-sm sm:text-xs text-foreground break-words">
                              {{ ep.title || t('calendar.episodeFallback', { number: ep.episode_number }) }}
                            </span>
                            <Badge
                              v-if="filesForEpisode(ep.id).length > 1"
                              variant="outline"
                              class="border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-400 text-[10px]"
                            >
                              {{ t('media.seasons.duplicateFiles', { count: filesForEpisode(ep.id).length }) }}
                            </Badge>
                          </div>

                          <!-- Owned episode spec line(s) -->
                          <template v-if="filesForEpisode(ep.id).length > 0">
                            <div
                              v-for="f in filesForEpisode(ep.id)"
                              :key="f.id"
                              :title="f.relative_path"
                              class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 text-[11px] text-muted-foreground"
                            >
                              <div class="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5">
                                <span
                                  v-if="fileQualityLabel(f)"
                                  class="font-semibold text-emerald-700 dark:text-emerald-400"
                                >
                                  {{ fileQualityLabel(f) }}
                                </span>
                                <template v-if="f.hdr_format">
                                  <span v-if="fileQualityLabel(f)" aria-hidden="true">·</span>
                                  <span class="font-medium text-sky-700 dark:text-sky-400">{{ f.hdr_format }}</span>
                                </template>
                                <template v-if="f.video_codec">
                                  <span aria-hidden="true">·</span>
                                  <span>{{ f.video_codec }}</span>
                                </template>
                                <template v-if="f.audio_codec">
                                  <span aria-hidden="true">·</span>
                                  <span>{{ f.audio_codec }}{{ f.audio_channels ? ` ${f.audio_channels}` : '' }}</span>
                                </template>
                                <span aria-hidden="true">·</span>
                                <span class="font-mono tabular-nums">{{ formatSize(f.size_bytes) }}</span>
                                <template v-if="f.release_group">
                                  <span aria-hidden="true">·</span>
                                  <span class="font-mono">-{{ f.release_group }}</span>
                                </template>
                                <template v-if="f.custom_format_score != null && f.custom_format_score !== 0">
                                  <span aria-hidden="true">·</span>
                                  <span
                                    class="font-medium tabular-nums"
                                    :class="
                                      f.custom_format_score > 0
                                        ? 'text-emerald-700 dark:text-emerald-400'
                                        : 'text-destructive'
                                    "
                                  >
                                    CF {{ f.custom_format_score > 0 ? `+${f.custom_format_score}` : f.custom_format_score }}
                                  </span>
                                </template>
                              </div>
                              <div
                                v-if="filesForEpisode(ep.id).length > 1"
                                class="flex shrink-0 items-center gap-1"
                              >
                                <Button
                                  v-if="canManage && hasAnyEpisodes"
                                  size="icon"
                                  variant="ghost"
                                  class="size-8 sm:size-6"
                                  :aria-label="t('media.seasons.reassignFileAria')"
                                  :title="t('media.seasons.reassignFileAria')"
                                  @click="openMatchFile(f)"
                                >
                                  <Link2 class="size-3" />
                                </Button>
                                <Button
                                  v-if="canDelete"
                                  size="icon"
                                  variant="ghost"
                                  class="size-8 sm:size-6 text-destructive hover:text-destructive"
                                  :aria-label="t('media.versions.deleteFileAria')"
                                  :title="t('media.versions.deleteFileAria')"
                                  @click="openDeleteFile(f)"
                                >
                                  <Trash2 class="size-3" />
                                </Button>
                              </div>
                            </div>
                          </template>

                          <!-- Missing or Unaired status sub-line -->
                          <div
                            v-else-if="isEpisodeUpcoming(ep)"
                            class="text-[11px] font-medium text-sky-700 dark:text-sky-400"
                          >
                            Unaired
                          </div>
                          <div
                            v-else
                            class="text-[11px] font-medium text-amber-700 dark:text-amber-400"
                          >
                            {{ t('library.missing') }}
                          </div>
                        </div>
                      </div>

                      <!-- Right: Dedicated Air Date Column + Action Icons -->
                      <div class="flex flex-wrap sm:flex-nowrap items-center justify-between sm:justify-end gap-2 shrink-0 pl-7 sm:pl-0">
                        <div
                          v-if="ep.air_date"
                          class="inline-flex items-center justify-between gap-2 rounded-md border bg-background/80 px-2.5 py-1 text-[11px] tabular-nums sm:w-44"
                          :title="ep.air_timestamp ? t('media.seasons.airTimeTooltip', { time: formatDateTime(ep.air_timestamp, undefined, locale) }) : undefined"
                        >
                          <span class="inline-flex items-center gap-1.5 text-foreground">
                            <Calendar class="size-3 shrink-0 text-muted-foreground" />
                            <span>{{ formatEpisodeAirDate(ep.air_date) }}</span>
                          </span>
                          <span
                            v-if="formatEpisodeAirRelative(ep)"
                            class="text-[10px] font-medium"
                            :class="
                              isEpisodeUpcoming(ep)
                                ? 'text-sky-700 dark:text-sky-400'
                                : 'text-muted-foreground'
                            "
                          >
                            {{ formatEpisodeAirRelative(ep) }}
                          </span>
                        </div>

                        <div class="flex items-center gap-1 shrink-0">
                          <Button
                            v-if="canQueueManage && activeVersion"
                            size="icon"
                            variant="ghost"
                            class="size-10 sm:size-7"
                            :title="t('media.seasons.autoSearchEpisodeTitle')"
                            :aria-label="t('media.seasons.autoSearchTarget', { target: `S${pad2(ep.season_number)}E${pad2(ep.episode_number)}` })"
                            :disabled="autoSearching"
                            @click="runAutoSearch(activeVersion, { season: ep.season_number, episode: ep.episode_number, episodeId: ep.id })"
                          >
                            <LoaderCircle
                              v-if="autoSearchingKey === `ep:${ep.id}`"
                              class="size-3.5 animate-spin text-amber-600 dark:text-amber-400"
                            />
                            <Zap v-else class="size-3.5 text-amber-600 dark:text-amber-400" />
                          </Button>
                          <Button
                            v-if="activeVersion"
                            size="icon"
                            variant="ghost"
                            class="size-10 sm:size-7"
                            :title="t('media.seasons.interactiveSearchEpisodeTitle')"
                            :aria-label="t('media.seasons.interactiveSearchTarget', { target: `S${pad2(ep.season_number)}E${pad2(ep.episode_number)}` })"
                            @click="openInteractiveSearch(activeVersion, { season: ep.season_number, episode: ep.episode_number, episodeId: ep.id })"
                          >
                            <Search class="size-3.5" />
                          </Button>
                          <Button
                            v-if="filesForEpisode(ep.id).length === 1 && canManage && hasAnyEpisodes"
                            size="icon"
                            variant="ghost"
                            class="size-10 sm:size-7"
                            :aria-label="t('media.seasons.reassignFileAria')"
                            :title="t('media.seasons.reassignFileAria')"
                            @click="openMatchFile(filesForEpisode(ep.id)[0]!)"
                          >
                            <Link2 class="size-3.5" />
                          </Button>
                          <Button
                            v-if="filesForEpisode(ep.id).length === 1 && canDelete"
                            size="icon"
                            variant="ghost"
                            class="size-10 sm:size-7 text-destructive hover:text-destructive"
                            :aria-label="t('media.versions.deleteFileAria')"
                            :title="t('media.versions.deleteFileAria')"
                            @click="openDeleteFile(filesForEpisode(ep.id)[0]!)"
                          >
                            <Trash2 class="size-3.5" />
                          </Button>
                        </div>
                      </div>
                    </div>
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
                  {{ isSeries ? t('media.infoRail.seriesInfo') : t('media.infoRail.mediaInfo') }}
                </CardTitle>
              </CardHeader>
              <CardContent class="space-y-2.5 text-xs">
                <div class="flex items-center justify-between">
                  <span class="text-muted-foreground">{{ t('media.infoRail.status') }}</span>
                  <span class="font-medium">{{ formatStatus(item.status) }}</span>
                </div>
                <div v-if="isSeries" class="flex items-center justify-between">
                  <span class="text-muted-foreground">{{ t('media.infoRail.seasons') }}</span>
                  <span class="font-medium">
                    {{ regularSeasons.length }}{{ hasSpecials ? t('media.infoRail.plusSpecials') : '' }}
                  </span>
                </div>
                <div v-if="isMovie && item.minimum_availability" class="flex items-center justify-between">
                  <span class="text-muted-foreground">{{ t('media.infoRail.minAvail') }}</span>
                  <span class="capitalize">{{ item.minimum_availability.replace('_', ' ') }}</span>
                </div>
                <div v-if="item.in_cinemas_date" class="flex items-center justify-between">
                  <span class="text-muted-foreground">{{ t('media.infoRail.inCinemas') }}</span>
                  <span class="font-mono">{{ item.in_cinemas_date }}</span>
                </div>
                <div v-if="item.digital_release_date" class="flex items-center justify-between">
                  <span class="text-muted-foreground">{{ t('media.infoRail.digital') }}</span>
                  <span class="font-mono">{{ item.digital_release_date }}</span>
                </div>
                <div v-if="item.physical_release_date" class="flex items-center justify-between">
                  <span class="text-muted-foreground">{{ t('media.infoRail.physical') }}</span>
                  <span class="font-mono">{{ item.physical_release_date }}</span>
                </div>
                <div v-if="isSeries && item.series_type" class="flex items-center justify-between gap-2">
                  <span class="shrink-0 text-muted-foreground">{{ t('media.infoRail.seriesType') }}</span>
                  <span class="min-w-0 truncate capitalize">{{ item.series_type }}</span>
                </div>
                <div v-if="isSeries && item.network_name" class="flex items-center justify-between gap-2">
                  <span class="shrink-0 text-muted-foreground">{{ t('media.infoRail.network') }}</span>
                  <span class="min-w-0 truncate">{{ item.network_name }}</span>
                </div>
                <div v-if="isSeries && item.broadcast_type" class="flex items-center justify-between gap-2">
                  <span class="shrink-0 text-muted-foreground">{{ t('media.infoRail.releaseType') }}</span>
                  <Badge
                    variant="outline"
                    class="text-[10px] capitalize"
                    :title="
                      item.broadcast_type === 'broadcast'
                        ? t('media.infoRail.broadcastTooltip')
                        : t('media.infoRail.streamingTooltip')
                    "
                  >
                    {{ item.broadcast_type }}
                  </Badge>
                </div>
                <div v-if="isSeries && item.tvmaze_id" class="flex items-center justify-between gap-2">
                  <span class="shrink-0 text-muted-foreground">{{ t('media.infoRail.tvmazeId') }}</span>
                  <span class="font-mono text-xs text-muted-foreground">#{{ item.tvmaze_id }}</span>
                </div>
                <div v-if="item.runtime_mins" class="flex items-center justify-between">
                  <span class="text-muted-foreground">{{ t('media.infoRail.runtime') }}</span>
                  <span>{{ t('media.infoRail.runtimeMin', { mins: item.runtime_mins }) }}</span>
                </div>
                <div v-if="item.content_rating" class="flex items-center justify-between">
                  <span class="text-muted-foreground">{{ t('media.infoRail.rating') }}</span>
                  <span>{{ item.content_rating }}</span>
                </div>
                <div class="flex items-center justify-between">
                  <span class="text-muted-foreground">{{ t('media.infoRail.versions') }}</span>
                  <span class="font-medium">{{ item.versions.length }}</span>
                </div>
                <div class="flex items-center justify-between">
                  <span class="text-muted-foreground">{{ t('media.infoRail.monitoring') }}</span>
                  <span :class="isAnyMonitored ? 'font-medium text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'">
                    {{ isAnyMonitored ? t('library.monitored') : t('library.unmonitored') }}
                  </span>
                </div>
                <div v-if="item.tags && item.tags.length > 0" class="flex flex-wrap gap-1 pt-1">
                  <Badge v-for="tag in item.tags" :key="tag" variant="outline" class="text-[10px]">
                    #{{ tag }}
                  </Badge>
                </div>
                <div class="flex items-center justify-between border-t pt-2.5">
                  <span class="inline-flex items-center gap-1.5 text-muted-foreground">
                    <HardDrive class="size-3.5" />
                    {{ t('media.infoRail.totalDisk') }}
                  </span>
                  <span class="font-mono font-medium">{{ formatSize(totalBytes) }}</span>
                </div>
              </CardContent>
            </Card>
          </aside>
        </div>
      </template>
    </div>

    <!-- Match File to Episode Modal -->
    <div
      v-if="fileToMatch && item"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
    >
      <Card
        role="dialog"
        aria-modal="true"
        :aria-label="t('media.matchFileModal.title')"
        class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden shadow-2xl"
      >
        <CardHeader class="flex shrink-0 flex-row items-start justify-between gap-3 space-y-0 border-b p-4 sm:p-6">
          <div class="min-w-0">
            <CardTitle class="text-base">{{ t('media.matchFileModal.title') }}</CardTitle>
            <CardDescription class="font-mono text-xs break-all">
              {{ fileToMatch.relative_path }}
            </CardDescription>
          </div>
          <Button size="icon" variant="ghost" class="size-10 sm:size-8 shrink-0" :aria-label="t('media.matchFileModal.closeAria')" :disabled="savingFileMatch" @click="fileToMatch = null">
            <X class="size-4" />
          </Button>
        </CardHeader>
        <CardContent class="flex-1 min-h-0 space-y-4 overflow-y-auto p-4 sm:p-6">
          <div
            v-if="fileMatchError"
            class="rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive"
          >
            {{ fileMatchError }}
          </div>
          <div class="space-y-1.5">
            <Label for="match-episode-select">{{ t('media.matchFileModal.episodeLabel') }}</Label>
            <select
              id="match-episode-select"
              v-model="matchEpisodeId"
              class="h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 text-base sm:text-sm"
            >
              <option value="">{{ t('media.matchFileModal.unmatchedOption') }}</option>
              <optgroup
                v-for="s in item.seasons"
                :key="s.id"
                :label="s.season_number === 0 ? t('media.seasons.specials') : t('media.seasons.seasonNumber', { number: s.season_number })"
              >
                <option v-for="ep in s.episodes" :key="ep.id" :value="ep.id">
                  S{{ pad2(ep.season_number) }}E{{ pad2(ep.episode_number) }} — {{ ep.title || t('calendar.episodeFallback', { number: ep.episode_number }) }}
                </option>
              </optgroup>
            </select>
          </div>
        </CardContent>
        <div class="flex shrink-0 justify-end gap-2 border-t px-4 py-3 sm:px-6">
          <Button size="sm" variant="ghost" class="min-h-10 sm:min-h-9" :disabled="savingFileMatch" @click="fileToMatch = null">{{ t('common.cancel') }}</Button>
          <Button size="sm" class="min-h-10 sm:min-h-9" :disabled="savingFileMatch" @click="saveFileMatch">
            {{ savingFileMatch ? t('common.saving') : t('media.matchFileModal.saveMatch') }}
          </Button>
        </div>
      </Card>
    </div>

    <!-- Delete File Confirmation Modal -->
    <div
      v-if="fileToDelete && item"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
    >
      <Card
        role="dialog"
        aria-modal="true"
        :aria-label="t('media.deleteFileModal.aria')"
        class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden shadow-2xl"
      >
        <CardHeader class="flex shrink-0 flex-row items-start justify-between gap-3 space-y-0 border-b p-4 sm:p-6">
          <div class="min-w-0">
            <CardTitle class="text-base text-destructive">{{ t('media.deleteFileModal.title') }}</CardTitle>
            <CardDescription>
              <template v-if="item.recycle_bin_path">
                {{ t('media.deleteFileModal.recyclePrefix') }}<code class="font-mono text-foreground">{{ item.recycle_bin_path }}</code>{{ t('media.deleteFileModal.recycleSuffix') }}
              </template>
              <template v-else>
                {{ t('media.deleteFileModal.permanentDescription') }}
              </template>
            </CardDescription>
          </div>
          <Button size="icon" variant="ghost" class="size-10 sm:size-8 shrink-0" :aria-label="t('media.deleteFileModal.closeAria')" :disabled="deletingFile" @click="fileToDelete = null">
            <X class="size-4" />
          </Button>
        </CardHeader>
        <CardContent class="flex-1 min-h-0 space-y-4 overflow-y-auto p-4 sm:p-6">
          <div
            v-if="fileDeleteError"
            class="rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive"
          >
            {{ fileDeleteError }}
          </div>
          <div
            v-if="auth.readOnlyMode"
            class="rounded-lg border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs text-amber-800 dark:text-amber-300"
          >
            {{ t('media.deleteFileModal.readOnlyBlocked') }}
          </div>
          <div class="rounded-md border bg-muted/40 p-3 text-xs space-y-1">
            <p class="font-mono break-all">{{ fileToDelete.relative_path }}</p>
            <p class="tabular-nums text-muted-foreground">{{ formatSize(fileToDelete.size_bytes) }}</p>
          </div>
        </CardContent>
        <div class="flex shrink-0 justify-end gap-2 border-t px-4 py-3 sm:px-6">
          <Button size="sm" variant="ghost" class="min-h-10 sm:min-h-9" :disabled="deletingFile" @click="fileToDelete = null">{{ t('common.cancel') }}</Button>
          <Button size="sm" variant="destructive" class="min-h-10 sm:min-h-9" :disabled="deletingFile || auth.readOnlyMode" @click="confirmDeleteFile">
            {{ deletingFile ? t('media.deleteFileModal.deleting') : item.recycle_bin_path ? t('media.deleteFileModal.moveToRecycle') : t('media.deleteFileModal.deletePermanently') }}
          </Button>
        </div>
      </Card>
    </div>

    <!-- Remove Version Target Confirmation Modal -->
    <div
      v-if="versionToRemove && item"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
    >
      <Card
        role="dialog"
        aria-modal="true"
        :aria-label="t('media.removeVersionModal.aria', { label: versionToRemove.label })"
        class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden shadow-2xl"
      >
        <CardHeader class="flex shrink-0 flex-row items-start justify-between gap-3 space-y-0 border-b p-4 sm:p-6">
          <div class="min-w-0">
            <CardTitle class="text-base text-destructive">{{ t('media.removeVersionModal.title', { label: versionToRemove.label }) }}</CardTitle>
            <CardDescription>
              {{ t('media.removeVersionModal.description') }}
            </CardDescription>
          </div>
          <Button size="icon" variant="ghost" class="size-10 sm:size-8 shrink-0" :aria-label="t('media.removeVersionModal.closeAria')" :disabled="removingVersion" @click="versionToRemove = null">
            <X class="size-4" />
          </Button>
        </CardHeader>
        <CardContent class="flex-1 min-h-0 space-y-4 overflow-y-auto p-4 sm:p-6">
          <div
            v-if="removeVersionError"
            class="rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive"
          >
            {{ removeVersionError }}
          </div>
          <div class="rounded-md border bg-muted/40 p-3 text-xs space-y-1">
            <p class="font-mono break-all">{{ versionToRemove.folder_path }}</p>
            <p class="text-muted-foreground">
              {{ t('media.removeVersionModal.filesPreserved', { files: t('media.versions.fileCount', versionToRemove.files.length) }) }}
            </p>
          </div>
        </CardContent>
        <div class="flex shrink-0 justify-end gap-2 border-t px-4 py-3 sm:px-6">
          <Button size="sm" variant="ghost" class="min-h-10 sm:min-h-9" :disabled="removingVersion" @click="versionToRemove = null">{{ t('common.cancel') }}</Button>
          <Button size="sm" variant="destructive" class="min-h-10 sm:min-h-9" :disabled="removingVersion" @click="confirmRemoveVersion">
            {{ removingVersion ? t('media.removeVersionModal.removing') : t('media.removeVersionModal.confirm') }}
          </Button>
        </div>
      </Card>
    </div>

    <!-- Delete Confirmation Modal -->
    <div
      v-if="showDeleteModal && item"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
    >
      <Card
        role="dialog"
        aria-modal="true"
        :aria-label="t('media.deleteTitleModal.aria', { title: item.title })"
        class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden shadow-2xl"
      >
        <CardHeader class="flex shrink-0 flex-row items-start justify-between gap-3 space-y-0 border-b p-4 sm:p-6">
          <div class="min-w-0">
            <CardTitle class="text-base text-destructive">{{ t('media.deleteTitleModal.title', { title: item.title }) }}</CardTitle>
            <CardDescription>
              {{ t('media.deleteTitleModal.description') }}
            </CardDescription>
          </div>
          <Button size="icon" variant="ghost" class="size-10 sm:size-8 shrink-0" :aria-label="t('media.deleteTitleModal.closeAria')" :disabled="deleting" @click="showDeleteModal = false">
            <X class="size-4" />
          </Button>
        </CardHeader>
        <CardContent class="flex-1 min-h-0 space-y-4 overflow-y-auto p-4 sm:p-6">
          <div
            v-if="deleteModalError"
            class="rounded-md border border-destructive/40 bg-destructive/10 p-2.5 text-xs text-destructive"
          >
            {{ deleteModalError }}
          </div>
          <div
            v-if="auth.readOnlyMode"
            class="rounded-lg border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs text-amber-800 dark:text-amber-300"
          >
            {{ t('media.deleteTitleModal.readOnlyBlocked') }}
          </div>
          <label
            class="flex min-h-10 sm:min-h-0 items-center gap-2 text-sm"
            :class="auth.readOnlyMode ? 'cursor-not-allowed opacity-60' : 'cursor-pointer'"
          >
            <input v-model="deleteFiles" type="checkbox" :disabled="auth.readOnlyMode" class="size-4 accent-destructive" />
            {{ item.recycle_bin_path ? t('media.deleteTitleModal.alsoRecycle') : t('media.deleteTitleModal.alsoDelete') }}
          </label>
          <div
            v-if="deleteFiles && item.versions.length > 0"
            class="rounded-lg border border-destructive/40 bg-destructive/10 p-3 text-xs text-destructive space-y-2"
          >
            <p class="font-semibold tabular-nums">
              {{
                t('media.deleteTitleModal.filesSummary', {
                  files: t('media.versions.fileCount', totalIndexedFileCount),
                  size: formatSize(totalIndexedSizeBytes),
                  versions: t('media.deleteTitleModal.versionCount', item.versions.length),
                })
              }}
            </p>
            <p>
              <template v-if="item.recycle_bin_path">
                {{ t('media.deleteTitleModal.recycleListPrefix') }}<code class="font-mono break-all">{{ item.recycle_bin_path }}</code>{{ t('media.deleteTitleModal.recycleListSuffix') }}
              </template>
              <template v-else>
                <strong>{{ t('media.deleteTitleModal.permanentWarningStrong') }}</strong> {{ t('media.deleteTitleModal.permanentWarningBody') }}
              </template>
            </p>
            <p v-for="v in item.versions" :key="v.id" class="font-mono break-all text-[11px]">
              {{ v.folder_path }} ({{ t('media.versions.fileCount', v.files.length) }} · {{ formatSize(v.total_size_bytes) }})
            </p>
          </div>
          <div v-if="requiresTypedDeleteConfirm" class="space-y-1.5">
            <Label for="delete-confirm-input" class="text-xs">
              {{ t('media.deleteTitleModal.typedConfirmPrefix') }} <span class="font-mono font-semibold text-foreground">DELETE</span> {{ t('media.deleteTitleModal.typedConfirmOr') }} <span class="font-semibold text-foreground">{{ item.title }}</span> {{ t('media.deleteTitleModal.typedConfirmSuffix', { count: totalIndexedFileCount }) }}
            </Label>
            <Input
              id="delete-confirm-input"
              v-model="deleteConfirmInput"
              autocomplete="off"
              :placeholder="t('media.deleteTitleModal.typedConfirmPlaceholder')"
              class="h-10 sm:h-9 text-base sm:text-sm"
            />
          </div>
          <label class="flex min-h-10 sm:min-h-0 items-center gap-2 text-sm cursor-pointer">
            <input v-model="addExclusion" type="checkbox" class="size-4 accent-primary" />
            {{ t('media.deleteTitleModal.addExclusion') }}
          </label>
        </CardContent>
        <div class="flex shrink-0 justify-end gap-2 border-t px-4 py-3 sm:px-6">
          <Button size="sm" variant="ghost" class="min-h-10 sm:min-h-9" :disabled="deleting" @click="showDeleteModal = false">{{ t('common.cancel') }}</Button>
          <Button
            size="sm"
            variant="destructive"
            class="min-h-10 sm:min-h-9"
            :disabled="deleting || (deleteFiles && auth.readOnlyMode) || !typedDeleteConfirmed"
            @click="confirmDeleteMedia"
          >
            {{
              deleting
                ? t('media.deleteFileModal.deleting')
                : deleteFiles
                  ? item.recycle_bin_path
                    ? t('media.deleteTitleModal.deleteAndRecycle')
                    : t('media.deleteTitleModal.deleteAndFiles')
                  : t('media.deleteTitleModal.removeFromLibrary')
            }}
          </Button>
        </div>
      </Card>
    </div>

    <!-- Interactive Search Modal -->
    <div
      v-if="showSearchModal"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
    >
      <Card
        role="dialog"
        aria-modal="true"
        :aria-label="t('media.searchModal.title', { context: searchContextLabel })"
        class="flex max-h-[90dvh] w-full max-w-6xl flex-col overflow-hidden shadow-2xl"
      >
        <CardHeader class="shrink-0 flex-row items-start justify-between gap-3 border-b pb-3">
          <div class="min-w-0 space-y-1">
            <CardTitle class="text-base break-words">{{ t('media.searchModal.title', { context: searchContextLabel }) }}</CardTitle>
            <CardDescription v-if="searchResp" class="flex flex-wrap items-center gap-x-2 gap-y-1">
              <span>{{ t('media.searchModal.queryLabel') }} <span class="font-mono break-all text-foreground">{{ searchResp.query_used }}</span></span>
              <span v-if="searchResp.profile_name">· {{ t('media.searchModal.profileLabel') }} <span class="font-medium text-foreground">{{ searchResp.profile_name }}</span></span>
              <span>· {{ t('media.searchModal.releaseCount', { count: searchResp.releases.length }) }}</span>
            </CardDescription>
            <div v-if="searchResp?.indexer_statuses?.length" class="flex flex-wrap gap-1.5 pt-1">
              <Badge
                v-for="st in searchResp.indexer_statuses"
                :key="st.indexer_id || st.indexer_name"
                :variant="st.status === 'ok' ? 'secondary' : 'destructive'"
                class="text-[10px]"
                :title="st.error || undefined"
              >
                {{
                  st.status === 'ok'
                    ? `${st.indexer_name}: ${st.results_count} (${st.elapsed_ms}ms)`
                    : `${st.indexer_name}: ${st.error ? `${st.status} — ${st.error}` : st.status}`
                }}
              </Badge>
            </div>
          </div>
          <Button size="icon" variant="ghost" :aria-label="t('media.searchModal.closeAria')" @click="showSearchModal = false">
            <X class="size-4" />
          </Button>
        </CardHeader>

        <!-- Pinned Filter & Sort Bar -->
        <div
          v-if="!searchingReleases && searchResp && searchResp.releases.length > 0"
          class="shrink-0 flex flex-wrap items-center justify-between gap-2 border-b bg-muted/20 px-4 py-3 sm:px-6"
        >
          <div class="flex w-full sm:w-auto flex-wrap items-center gap-2">
            <Input
              v-model="releaseFilterText"
              :placeholder="t('media.searchModal.filterPlaceholder')"
              class="h-10 sm:h-8 w-full sm:w-64 text-base sm:text-sm"
            />
            <div
              v-if="searchResp.profile_id"
              class="flex items-center gap-1 rounded-md border bg-card p-0.5 text-xs"
            >
              <button
                type="button"
                class="rounded px-2.5 py-1 transition-colors cursor-pointer"
                :class="
                  !showAllReleases
                    ? 'bg-primary text-primary-foreground font-medium'
                    : 'text-muted-foreground hover:text-foreground'
                "
                @click="showAllReleases = false"
              >
                {{ t('media.searchModal.matchingProfile', { count: searchResp.releases.length - rejectedReleaseCount }) }}
              </button>
              <button
                type="button"
                class="rounded px-2.5 py-1 transition-colors cursor-pointer"
                :class="
                  showAllReleases
                    ? 'bg-primary text-primary-foreground font-medium'
                    : 'text-muted-foreground hover:text-foreground'
                "
                @click="showAllReleases = true"
              >
                {{ t('media.searchModal.showAll', { count: searchResp.releases.length }) }}
              </button>
            </div>
          </div>
          <div class="flex items-center gap-2 text-xs">
            <span class="text-muted-foreground">{{ t('library.sortLabel') }}</span>
            <select
              v-model="releaseSort"
              :aria-label="t('media.searchModal.sortReleasesAria')"
              class="h-10 sm:h-8 rounded-md border border-input bg-background px-2 text-base sm:text-sm"
            >
              <option value="best">{{ t('media.searchModal.sortBest') }}</option>
              <option value="score">{{ t('media.searchModal.sortScore') }}</option>
              <option value="size">{{ t('media.searchModal.sortSize') }}</option>
              <option value="age">{{ t('media.searchModal.sortAge') }}</option>
              <option value="seeders">{{ t('media.searchModal.sortSeeders') }}</option>
            </select>
          </div>
        </div>

        <CardContent class="flex-1 min-h-0 space-y-3 overflow-y-auto pt-4">
          <div
            v-if="searchModalError"
            class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
          >
            {{ searchModalError }}
          </div>
          <div v-if="searchingReleases" class="flex items-center justify-center gap-2 py-12 text-sm text-muted-foreground">
            <LoaderCircle class="size-4 animate-spin" />
            {{ t('media.searchModal.searchingIndexers') }}
          </div>

          <div v-else-if="searchResp && searchResp.releases.length === 0" class="py-12 text-center text-xs text-muted-foreground">
            {{ t('media.searchModal.noReleasesReturned') }}
          </div>

          <template v-else-if="searchResp">
            <div v-if="displayedReleases.length === 0" class="space-y-2 py-8 text-center text-xs text-muted-foreground">
              <p v-if="searchResp.profile_id && !showAllReleases && rejectedReleaseCount > 0">
                {{ t('media.searchModal.noReleasesMatchedPrefix') }} <span class="font-medium text-foreground">{{ searchResp.profile_name }}</span>
                {{ t('media.searchModal.rejectedHidden', rejectedReleaseCount) }}
              </p>
              <p v-else>
                {{ t('media.searchModal.noReleasesFilter') }}
              </p>
              <Button
                v-if="searchResp.profile_id && !showAllReleases && rejectedReleaseCount > 0"
                size="sm"
                variant="outline"
                class="h-7 text-xs"
                @click="showAllReleases = true"
              >
                {{ t('media.searchModal.showAll', { count: searchResp.releases.length }) }}
              </Button>
            </div>

            <template v-else>
              <!-- Mobile stacked release cards -->
              <div class="space-y-2 md:hidden">
                <div
                  v-for="rel in displayedReleases.slice(0, 100)"
                  :key="rel.release_token"
                  class="rounded-md border p-3 space-y-2 text-xs"
                  :class="!rel.accepted ? 'opacity-75' : ''"
                >
                  <div class="flex items-start justify-between gap-2">
                    <p class="min-w-0 flex-1 font-mono font-medium break-words leading-snug">
                      <template v-for="(seg, sIdx) in splitTitleForWrap(rel.release.title)" :key="sIdx">{{ seg }}<wbr v-if="sIdx < splitTitleForWrap(rel.release.title).length - 1" /></template>
                    </p>
                    <a
                      v-if="rel.release.info_url"
                      :href="rel.release.info_url"
                      target="_blank"
                      rel="noopener noreferrer"
                      class="mt-0.5 shrink-0 text-muted-foreground hover:text-foreground"
                      :title="t('media.searchModal.openIndexerDetails')"
                      :aria-label="t('media.searchModal.openIndexerDetails')"
                    >
                      <ExternalLink class="size-3.5" />
                    </a>
                  </div>
                  <div class="flex flex-wrap items-center gap-1.5">
                    <Badge
                      variant="outline"
                      class="px-1.5 py-0 text-[10px] font-semibold uppercase"
                      :class="
                        protocolLabel(rel.release.protocol) === 'NZB'
                          ? 'border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-400'
                          : 'border-violet-500/40 bg-violet-500/10 text-violet-700 dark:text-violet-400'
                      "
                    >
                      {{ protocolLabel(rel.release.protocol) }}
                    </Badge>
                    <span class="font-medium">{{ rel.release.indexer_name }}</span>
                    <span class="text-muted-foreground">· {{ formatAge(rel.release.age_hours) }}</span>
                    <span class="font-mono text-muted-foreground">· {{ formatSize(rel.release.size_bytes) }}</span>
                    <span v-if="rel.release.seeders !== null" class="text-muted-foreground">
                      · {{ rel.release.seeders }}<span v-if="rel.release.peers !== null">/{{ rel.release.peers }}</span>
                    </span>
                    <Badge
                      v-if="rel.release.download_volume_factor === 0"
                      variant="secondary"
                      class="bg-emerald-500/15 px-1 py-0 text-[9px] text-emerald-700 dark:text-emerald-400"
                    >
                      FL
                    </Badge>
                  </div>
                  <div class="flex flex-wrap items-center gap-1">
                    <Badge variant="secondary" class="text-[10px]">
                      {{ rel.evaluation?.quality || rel.quality || t('media.unknownStatus') }}
                    </Badge>
                    <span
                      v-if="rel.evaluation"
                      class="font-mono font-semibold"
                      :class="
                        rel.evaluation.custom_format_score > 0
                          ? 'text-emerald-600 dark:text-emerald-400'
                          : rel.evaluation.custom_format_score < 0
                            ? 'text-destructive'
                            : 'text-muted-foreground'
                      "
                    >
                      CF {{ formatScore(rel.evaluation.custom_format_score) }}
                    </span>
                    <Badge v-if="rel.edition_match === true" variant="success" class="px-1.5 py-0 text-[10px]">
                      {{ t('media.searchModal.editionMatch') }}
                    </Badge>
                    <Badge
                      v-if="rel.seadex"
                      :variant="rel.seadex.is_best ? 'success' : 'secondary'"
                      class="px-1.5 py-0 text-[10px]"
                    >
                      {{ rel.seadex.is_best ? 'SeaDex Best' : 'SeaDex Alt' }}
                    </Badge>
                    <Badge v-if="rel.parsed?.hdr_format" variant="outline" class="px-1.5 py-0 text-[10px]">
                      {{ rel.parsed.hdr_format }}
                    </Badge>
                    <Badge v-if="rel.parsed?.audio_codec" variant="outline" class="px-1.5 py-0 text-[10px]">
                      {{ rel.parsed.audio_codec }}
                    </Badge>
                    <Badge
                      v-for="lang in (rel.languages?.length ? rel.languages : ['English'])"
                      :key="lang"
                      variant="outline"
                      class="px-1.5 py-0 text-[10px]"
                    >
                      {{ lang }}
                    </Badge>
                  </div>
                  <ul
                    v-if="!rel.accepted && rel.rejection_reasons.length > 0"
                    class="space-y-0.5 pl-3.5 list-disc text-[11px] text-destructive"
                  >
                    <li v-for="(reason, rIdx) in rel.rejection_reasons" :key="rIdx">{{ reason }}</li>
                  </ul>
                  <Button
                    v-if="canQueueManage"
                    size="sm"
                    :variant="rel.accepted ? 'default' : 'outline'"
                    class="w-full min-h-10 text-xs"
                    :disabled="grabbingToken !== null || isMissingClientRejection(rel)"
                    :title="
                      isMissingClientRejection(rel)
                        ? t('media.searchModal.noClientTooltip')
                        : rel.accepted
                          ? t('media.searchModal.grabTooltip')
                          : t('media.searchModal.overrideTooltip')
                    "
                    @click="grabRelease(rel)"
                  >
                    <Download class="size-3.5" />
                    {{
                      grabbingToken === rel.release_token
                        ? t('media.searchModal.grabbing')
                        : isMissingClientRejection(rel)
                          ? t('media.searchModal.noClient')
                          : rel.accepted
                            ? t('media.searchModal.grab')
                            : t('media.searchModal.override')
                    }}
                  </Button>
                </div>
              </div>

              <!-- Desktop table -->
              <div class="hidden md:block overflow-x-auto rounded-md border">
                <table class="w-full text-left text-xs">
                  <thead class="sticky top-0 z-10 border-b bg-muted/95 backdrop-blur-xs text-[11px] uppercase tracking-wider text-muted-foreground">
                    <tr>
                      <th class="px-3 py-2">{{ t('media.searchModal.table.source') }}</th>
                      <th class="px-3 py-2">{{ t('media.searchModal.table.age') }}</th>
                      <th class="px-3 py-2">{{ t('media.searchModal.table.title') }}</th>
                      <th class="px-3 py-2">{{ t('media.searchModal.table.size') }}</th>
                      <th class="px-3 py-2">{{ t('media.searchModal.table.language') }}</th>
                      <th class="px-3 py-2">{{ t('media.searchModal.table.quality') }}</th>
                      <th class="px-3 py-2" :title="t('media.searchModal.table.cfScoreTitle')">{{ t('media.searchModal.table.cfScore') }}</th>
                      <th v-if="canQueueManage" class="px-3 py-2 text-right">{{ t('media.searchModal.table.action') }}</th>
                    </tr>
                  </thead>
                  <tbody class="divide-y">
                    <tr
                      v-for="rel in displayedReleases.slice(0, 100)"
                      :key="rel.release_token"
                      class="align-top transition-colors hover:bg-muted/20"
                      :class="!rel.accepted ? 'opacity-75' : ''"
                    >
                      <!-- Source -->
                      <td class="px-3 py-2.5 whitespace-nowrap">
                        <div class="flex flex-col gap-1">
                          <div class="flex items-center gap-1.5">
                            <Badge
                              variant="outline"
                              class="px-1.5 py-0 text-[10px] font-semibold uppercase"
                              :class="
                                protocolLabel(rel.release.protocol) === 'NZB'
                                  ? 'border-sky-500/40 bg-sky-500/10 text-sky-700 dark:text-sky-400'
                                  : 'border-violet-500/40 bg-violet-500/10 text-violet-700 dark:text-violet-400'
                              "
                            >
                              {{ protocolLabel(rel.release.protocol) }}
                            </Badge>
                            <span class="font-medium">{{ rel.release.indexer_name }}</span>
                          </div>
                          <div class="flex items-center gap-1.5 text-[11px] text-muted-foreground">
                            <span v-if="rel.release.seeders !== null">
                              {{ rel.release.seeders }}<span v-if="rel.release.peers !== null"> / {{ rel.release.peers }}</span> {{ t('media.searchModal.table.peers') }}
                            </span>
                            <Badge
                              v-if="rel.release.download_volume_factor === 0"
                              variant="secondary"
                              class="bg-emerald-500/15 px-1 py-0 text-[9px] text-emerald-700 dark:text-emerald-400"
                            >
                              FL
                            </Badge>
                          </div>
                        </div>
                      </td>

                      <!-- Age -->
                      <td
                        class="px-3 py-2.5 whitespace-nowrap font-mono text-muted-foreground"
                        :title="rel.release.publish_date || undefined"
                      >
                        {{ formatAge(rel.release.age_hours) }}
                      </td>

                      <!-- Title & Details -->
                      <td class="px-3 py-2.5 max-w-md">
                        <div class="flex items-start gap-1.5">
                          <p class="font-mono font-medium break-words leading-snug" :title="rel.release.title">
                            <template v-for="(seg, sIdx) in splitTitleForWrap(rel.release.title)" :key="sIdx">{{ seg }}<wbr v-if="sIdx < splitTitleForWrap(rel.release.title).length - 1" /></template>
                          </p>
                          <a
                            v-if="rel.release.info_url"
                            :href="rel.release.info_url"
                            target="_blank"
                            rel="noopener noreferrer"
                            class="mt-0.5 shrink-0 text-muted-foreground hover:text-foreground"
                            :title="t('media.searchModal.openIndexerDetails')"
                            :aria-label="t('media.searchModal.openIndexerDetails')"
                          >
                            <ExternalLink class="size-3" />
                          </a>
                        </div>
                        <div class="mt-1 flex flex-wrap items-center gap-1">
                          <Badge v-if="rel.edition_match === true" variant="success" class="px-1.5 py-0 text-[10px]">
                            {{ t('media.searchModal.editionMatch') }}
                          </Badge>
                          <Badge
                            v-if="rel.seadex"
                            :variant="rel.seadex.is_best ? 'success' : 'secondary'"
                            class="px-1.5 py-0 text-[10px]"
                          >
                            {{ rel.seadex.is_best ? 'SeaDex Best' : 'SeaDex Alt' }}
                          </Badge>
                          <Badge v-if="rel.parsed?.hdr_format" variant="outline" class="px-1.5 py-0 text-[10px]">
                            {{ rel.parsed.hdr_format }}
                          </Badge>
                          <Badge v-if="rel.parsed?.audio_codec" variant="outline" class="px-1.5 py-0 text-[10px]">
                            {{ rel.parsed.audio_codec }}
                          </Badge>
                          <Badge v-if="rel.parsed?.release_group" variant="secondary" class="px-1.5 py-0 text-[10px]">
                            -{{ rel.parsed.release_group }}
                          </Badge>
                        </div>
                        <ul
                          v-if="!rel.accepted && rel.rejection_reasons.length > 0"
                          class="mt-1.5 space-y-0.5 pl-3.5 list-disc text-[11px] text-destructive"
                        >
                          <li v-for="(reason, rIdx) in rel.rejection_reasons" :key="rIdx">{{ reason }}</li>
                        </ul>
                      </td>

                      <!-- Size -->
                      <td class="px-3 py-2.5 whitespace-nowrap font-mono">
                        {{ formatSize(rel.release.size_bytes) }}
                      </td>

                      <!-- Language -->
                      <td class="px-3 py-2.5 whitespace-nowrap">
                        <div class="flex flex-wrap gap-1">
                          <Badge
                            v-for="lang in (rel.languages?.length ? rel.languages : ['English'])"
                            :key="lang"
                            variant="outline"
                            class="px-1.5 py-0 text-[10px]"
                          >
                            {{ lang }}
                          </Badge>
                        </div>
                      </td>

                      <!-- Quality -->
                      <td class="px-3 py-2.5 whitespace-nowrap">
                        <Badge variant="secondary" class="text-[10px]">
                          {{ rel.evaluation?.quality || rel.quality || t('media.unknownStatus') }}
                        </Badge>
                      </td>

                      <!-- Score -->
                      <td class="px-3 py-2.5">
                        <div v-if="rel.evaluation" class="space-y-1">
                          <span
                            class="font-mono font-semibold"
                            :class="
                              rel.evaluation.custom_format_score > 0
                                ? 'text-emerald-600 dark:text-emerald-400'
                                : rel.evaluation.custom_format_score < 0
                                  ? 'text-destructive'
                                  : 'text-muted-foreground'
                            "
                          >
                            {{ formatScore(rel.evaluation.custom_format_score) }}
                          </span>
                          <div
                            v-if="rel.evaluation.matched_formats?.length"
                            class="flex flex-wrap gap-1 max-w-52"
                          >
                            <Badge
                              v-for="mf in rel.evaluation.matched_formats"
                              :key="mf.id"
                              variant="outline"
                              class="px-1.5 py-0 text-[10px] whitespace-nowrap"
                              :class="mf.score < 0 ? 'border-destructive/40 text-destructive' : ''"
                            >
                              {{ mf.name }} {{ formatScore(mf.score) }}
                            </Badge>
                          </div>
                        </div>
                        <span v-else class="text-muted-foreground">—</span>
                      </td>

                      <!-- Action -->
                      <td v-if="canQueueManage" class="px-3 py-2.5 whitespace-nowrap text-right">
                        <Button
                          size="sm"
                          :variant="rel.accepted ? 'default' : 'outline'"
                          class="h-7 text-xs"
                          :disabled="grabbingToken !== null || isMissingClientRejection(rel)"
                          :title="
                            isMissingClientRejection(rel)
                              ? t('media.searchModal.noClientTooltip')
                              : rel.accepted
                                ? t('media.searchModal.grabTooltip')
                                : t('media.searchModal.overrideTooltip')
                          "
                          @click="grabRelease(rel)"
                        >
                          <Download class="size-3" />
                          {{
                            grabbingToken === rel.release_token
                              ? t('media.searchModal.grabbing')
                              : isMissingClientRejection(rel)
                                ? t('media.searchModal.noClient')
                                : rel.accepted
                                  ? t('media.searchModal.grab')
                                  : t('media.searchModal.override')
                          }}
                        </Button>
                      </td>
                    </tr>
                  </tbody>
                </table>
              </div>

              <p
                v-if="displayedReleases.length > 100"
                class="text-center text-xs text-muted-foreground"
              >
                Showing first 100 of {{ displayedReleases.length }} matching releases. Refine your filter to narrow results.
              </p>
            </template>
          </template>
        </CardContent>
      </Card>
  </div>
</template>

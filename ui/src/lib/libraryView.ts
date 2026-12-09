export interface MediaFileSummary {
  id: string
  episode_id?: string | null
  relative_path?: string
  size_bytes: number
  resolution: string | null
  video_codec?: string | null
  hdr_format: string | null
  audio_codec?: string | null
  audio_channels?: string | null
  release_group?: string | null
  quality_source?: string | null
  quality_tier?: string | null
  edition?: string | null
}

export interface VersionTargetSummary {
  id: string
  library_id: string
  label: string
  folder_path?: string
  quality_profile_id?: string | null
  quality_profile_name?: string | null
  monitored: boolean
  edition?: string | null
  cutoff_met?: boolean
  total_size_bytes: number
  file_count?: number
  best_resolution?: string | null
  best_hdr?: string | null
  files: MediaFileSummary[]
}

export interface LibraryMediaItem {
  id: string
  media_type: string
  tmdb_id?: number | null
  title: string
  sort_title?: string
  year: number | null
  overview: string | null
  poster_url: string | null
  backdrop_url?: string | null
  runtime_mins: number | null
  genres: string[]
  content_rating: string | null
  status: string
  collection_name?: string | null
  tags?: string[]
  created_at?: string
  season_count?: number
  episode_count?: number
  available_episode_count?: number
  versions: VersionTargetSummary[]
}

export type LibraryViewMode = 'poster' | 'overview' | 'table' | 'compact'
export type LibrarySortKey = 'title' | 'year' | 'rating' | 'added' | 'size' | 'runtime' | 'progress'
export type SortDirection = 'asc' | 'desc'

export interface LibraryFilterState {
  genre: string
  status: '' | 'available' | 'missing' | 'unmonitored' | 'cutoff_unmet'
  quality: '' | '4K' | '1080p' | 'HDR'
  contentRating: string
  multiVersion: boolean
  seriesStatus: string
}

export interface LibraryDisplayOptions {
  groupHeaders: boolean
  showBadges: boolean
  showMonitored: boolean
  showScrubber: boolean
  density: 1 | 2 | 3
}

export interface LibraryGroup {
  key: string
  anchorId: string
  items: LibraryMediaItem[]
}

export interface ScrubberTick {
  key: string
  anchorId: string
  active: boolean
}

export interface ScrubberModel {
  label: string
  ticks: ScrubberTick[]
}

const CONTENT_RATING_ORDER: Record<string, number> = {
  G: 1,
  'TV-Y': 2,
  'TV-Y7': 3,
  'TV-G': 4,
  PG: 5,
  'TV-PG': 6,
  'PG-13': 7,
  'TV-14': 8,
  R: 9,
  'TV-MA': 10,
  'NC-17': 11,
}

export function normalizeSortTitle(item: Pick<LibraryMediaItem, 'title' | 'sort_title'>): string {
  const raw = (item.sort_title || item.title || '').trim()
  return raw.replace(/^(the|a|an)\s+/i, '').trim()
}

export function getItemSizeBytes(item: LibraryMediaItem): number {
  return item.versions.reduce((sum, v) => {
    if (typeof v.total_size_bytes === 'number' && v.total_size_bytes > 0) {
      return sum + v.total_size_bytes
    }
    return sum + v.files.reduce((fs, f) => fs + (f.size_bytes || 0), 0)
  }, 0)
}

export function isItemMonitored(item: LibraryMediaItem): boolean {
  return item.versions.some((v) => v.monitored)
}

export function versionFileCount(v: VersionTargetSummary): number {
  return typeof v.file_count === 'number' ? v.file_count : v.files.length
}

export function getMissingMonitoredVersions(item: LibraryMediaItem): VersionTargetSummary[] {
  return item.versions.filter((v) => v.monitored && versionFileCount(v) === 0)
}

export function getCutoffUnmetVersions(item: LibraryMediaItem): VersionTargetSummary[] {
  return item.versions.filter((v) => v.monitored && versionFileCount(v) > 0 && v.cutoff_met === false)
}

export function isItemMissing(item: LibraryMediaItem): boolean {
  if (item.media_type !== 'movies' && (item.episode_count ?? 0) > 0) {
    return (item.available_episode_count ?? 0) < (item.episode_count ?? 0)
  }
  return item.versions.every((v) => versionFileCount(v) === 0)
}

export function hasMissingMonitoredVersion(item: LibraryMediaItem): boolean {
  if (item.media_type !== 'movies' && (item.episode_count ?? 0) > 0) {
    return (item.available_episode_count ?? 0) < (item.episode_count ?? 0)
  }
  return getMissingMonitoredVersions(item).length > 0
}

export function isItemCutoffUnmet(item: LibraryMediaItem): boolean {
  return getCutoffUnmetVersions(item).length > 0
}

export function getItemResolution(item: LibraryMediaItem): string | null {
  let rank = 0
  let best: string | null = null
  const consider = (raw: string | null | undefined) => {
    if (!raw) return
    const r = raw.toLowerCase()
    if ((r.includes('2160') || r.includes('4k')) && rank < 4) {
      rank = 4
      best = '4K'
    } else if (r.includes('1080') && rank < 3) {
      rank = 3
      best = '1080p'
    } else if (r.includes('720') && rank < 2) {
      rank = 2
      best = '720p'
    } else if (r && rank < 1) {
      rank = 1
      best = raw
    }
  }
  for (const v of item.versions) {
    if (v.best_resolution) {
      consider(v.best_resolution)
    }
    for (const f of v.files) {
      consider(f.resolution)
    }
  }
  return best
}

export function getItemHdr(item: LibraryMediaItem): string | null {
  const formatHdr = (raw: string): string => {
    const h = raw.toUpperCase()
    if (h.includes('DOVI') || h.includes('DOLBY') || h === 'DV') return 'DV'
    if (h.includes('HDR10+')) return 'HDR10+'
    if (h.includes('HDR10')) return 'HDR10'
    if (h.includes('HDR')) return 'HDR'
    return raw
  }
  for (const v of item.versions) {
    if (v.best_hdr) {
      return formatHdr(v.best_hdr)
    }
    for (const f of v.files) {
      if (f.hdr_format) {
        return formatHdr(f.hdr_format)
      }
    }
  }
  return null
}

export function getEpisodeProgressPct(item: LibraryMediaItem): number {
  const total = item.episode_count ?? 0
  if (total > 0) {
    const have = item.available_episode_count ?? 0
    return Math.min(100, Math.round((have / total) * 100))
  }
  return isItemMissing(item) ? 0 : 100
}

export function filterLibraryItems(
  items: LibraryMediaItem[],
  query: string,
  filters: LibraryFilterState,
): LibraryMediaItem[] {
  const q = query.trim().toLowerCase()
  return items.filter((item) => {
    if (q) {
      const matchesTitle = item.title.toLowerCase().includes(q)
      const matchesYear = item.year != null && String(item.year).includes(q)
      const matchesGenre = item.genres.some((g) => g.toLowerCase().includes(q))
      const matchesCollection = (item.collection_name || '').toLowerCase().includes(q)
      if (!matchesTitle && !matchesYear && !matchesGenre && !matchesCollection) return false
    }

    if (filters.genre && !item.genres.includes(filters.genre)) return false

    if (filters.status === 'missing' && !isItemMissing(item) && !hasMissingMonitoredVersion(item)) return false
    if (filters.status === 'available' && isItemMissing(item)) return false
    if (filters.status === 'unmonitored' && isItemMonitored(item)) return false
    if (filters.status === 'cutoff_unmet' && !isItemCutoffUnmet(item)) return false

    if (filters.quality === '4K' && getItemResolution(item) !== '4K') return false
    if (filters.quality === '1080p' && getItemResolution(item) !== '1080p') return false
    if (filters.quality === 'HDR' && !getItemHdr(item)) return false

    if (filters.contentRating) {
      const cr = (item.content_rating || 'NR').trim().toUpperCase()
      if (cr !== filters.contentRating.toUpperCase()) return false
    }

    if (filters.multiVersion && item.versions.length < 2) return false

    if (filters.seriesStatus) {
      if (item.status.toLowerCase() !== filters.seriesStatus.toLowerCase()) return false
    }

    return true
  })
}

const TITLE_COLLATOR = new Intl.Collator(undefined, { sensitivity: 'base' })

export function sortLibraryItems(
  items: LibraryMediaItem[],
  sortKey: LibrarySortKey,
  dir: SortDirection,
): LibraryMediaItem[] {
  if (items.length <= 1) return [...items]
  const mult = dir === 'asc' ? 1 : -1

  // Pre-compute sort keys once in O(N) (Schwartzian transform) and reuse a single
  // Intl.Collator instead of calling regex + localeCompare ~40,000 times on 3,500+ items.
  const decorated = items.map((item) => {
    const normTitle = normalizeSortTitle(item)
    let primary = 0
    switch (sortKey) {
      case 'year':
        primary = item.year ?? -1
        break
      case 'rating':
        primary = CONTENT_RATING_ORDER[(item.content_rating || '').trim().toUpperCase()] ?? 99
        break
      case 'added':
        primary = item.created_at ? Date.parse(item.created_at) : 0
        break
      case 'size':
        primary = getItemSizeBytes(item)
        break
      case 'runtime':
        primary = item.runtime_mins ?? 0
        break
      case 'progress':
        primary = getEpisodeProgressPct(item)
        break
      default:
        primary = 0
    }
    return { item, normTitle, primary }
  })

  if (sortKey === 'title') {
    decorated.sort((a, b) => TITLE_COLLATOR.compare(a.normTitle, b.normTitle) * mult)
  } else {
    decorated.sort((a, b) => {
      const diff = a.primary - b.primary
      if (diff !== 0) return diff * mult
      return TITLE_COLLATOR.compare(a.normTitle, b.normTitle) * mult
    })
  }

  return decorated.map((d) => d.item)
}

export function makeSectionAnchorId(key: string): string {
  return `lib-sec-${encodeURIComponent(key)}`
}

export function getGroupKey(
  item: LibraryMediaItem,
  sortKey: LibrarySortKey,
  nowMs: number = Date.now(),
): string {
  switch (sortKey) {
    case 'title': {
      const ch = normalizeSortTitle(item).charAt(0).toUpperCase()
      return /[A-Z]/.test(ch) ? ch : '#'
    }
    case 'year': {
      if (!item.year) return 'Unknown'
      const currentYear = new Date(nowMs).getFullYear()
      if (item.year >= currentYear - 3) return String(item.year)
      const decade = Math.floor(item.year / 10) * 10
      return `${decade}s`
    }
    case 'rating': {
      const cr = (item.content_rating || '').trim().toUpperCase()
      return cr || 'NR'
    }
    case 'added': {
      if (!item.created_at) return 'Older'
      const diffDays = Math.max(0, (nowMs - Date.parse(item.created_at)) / (1000 * 60 * 60 * 24))
      if (diffDays <= 2) return 'Today'
      if (diffDays <= 14) return '2 Wks'
      if (diffDays <= 45) return 'Month'
      if (diffDays <= 180) return '6 Mos'
      return 'Older'
    }
    case 'size': {
      const gb = getItemSizeBytes(item) / (1024 ** 3)
      if (gb <= 0) return '0 GB'
      if (gb >= 100) return '100GB+'
      if (gb >= 50) return '50GB+'
      if (gb >= 20) return '20GB+'
      if (gb >= 5) return '5GB+'
      return '<5GB'
    }
    case 'runtime': {
      const mins = item.runtime_mins ?? 0
      if (mins <= 0) return 'Unknown'
      if (mins >= 150) return '2.5h+'
      if (mins >= 120) return '2h+'
      if (mins >= 90) return '90m+'
      if (mins >= 45) return '45m+'
      return '<45m'
    }
    case 'progress': {
      const pct = getEpisodeProgressPct(item)
      if (pct === 100) return '100%'
      if (pct >= 75) return '75%+'
      if (pct > 0) return 'In Prog'
      return '0%'
    }
  }
}

export function groupLibraryItems(
  sortedItems: LibraryMediaItem[],
  sortKey: LibrarySortKey,
  nowMs: number = Date.now(),
): LibraryGroup[] {
  const map = new Map<string, LibraryMediaItem[]>()
  for (const item of sortedItems) {
    const key = getGroupKey(item, sortKey, nowMs)
    const bucket = map.get(key)
    if (bucket) {
      bucket.push(item)
    } else {
      map.set(key, [item])
    }
  }
  return Array.from(map.entries()).map(([key, items]) => ({
    key,
    anchorId: makeSectionAnchorId(key),
    items,
  }))
}

export function buildScrubberModel(
  sortKey: LibrarySortKey,
  dir: SortDirection,
  groups: LibraryGroup[],
): ScrubberModel {
  const presentKeys = new Set(groups.map((g) => g.key))

  if (sortKey === 'title') {
    const letters = ['#', ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('')]
    const ordered = dir === 'desc' ? [...letters].reverse() : letters
    return {
      label: dir === 'asc' ? 'A–Z' : 'Z–A',
      ticks: ordered.map((key) => ({
        key,
        anchorId: makeSectionAnchorId(key),
        active: presentKeys.has(key),
      })),
    }
  }

  const labelMap: Record<Exclude<LibrarySortKey, 'title'>, string> = {
    year: 'Year',
    rating: 'Rating',
    added: 'Added',
    size: 'Size',
    runtime: 'Length',
    progress: 'Eps',
  }

  return {
    label: labelMap[sortKey],
    ticks: groups.map((g) => ({
      key: g.key,
      anchorId: g.anchorId,
      active: true,
    })),
  }
}

export function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let value = bytes
  let idx = 0
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024
    idx++
  }
  return `${value >= 100 ? value.toFixed(0) : value.toFixed(1)} ${units[idx]}`
}

export function formatRelativeDate(iso?: string, nowMs: number = Date.now()): string {
  if (!iso) return '—'
  const ts = Date.parse(iso)
  if (Number.isNaN(ts)) return '—'
  const diffDays = Math.floor(Math.max(0, nowMs - ts) / (1000 * 60 * 60 * 24))
  if (diffDays === 0) return 'Today'
  if (diffDays === 1) return 'Yesterday'
  if (diffDays < 30) return `${diffDays}d ago`
  if (diffDays < 365) return `${Math.round(diffDays / 30)}mo ago`
  return `${(diffDays / 365).toFixed(1)}y ago`
}

export interface RootFolderHealth {
  path: string
  exists: boolean
  is_dir: boolean
  readable: boolean
  writable: boolean
  free_bytes: number | null
  total_bytes: number | null
  device_id: number | null
}

export interface LibraryRootFolder {
  id: string
  path: string
  is_default: boolean
  health: RootFolderHealth
}

export interface DiskSpaceSummary {
  freeBytes: number
  totalBytes: number
  usedBytes: number
  usedPct: number
  volumeCount: number
}

function volumeKeyForRootFolder(rf: LibraryRootFolder): string {
  const { health } = rf
  if (typeof health.device_id === 'number') {
    return `dev:${health.device_id}`
  }
  const rawPath = (health.path || rf.path || '').trim()
  const winDrive = rawPath.match(/^([A-Za-z]:)[\\/]/)
  if (winDrive) {
    return `win:${winDrive[1].toUpperCase()}`
  }
  const uncShare = rawPath.match(/^(\\\\[^\\]+\\[^\\]+)/)
  if (uncShare) {
    return `unc:${uncShare[1].toLowerCase()}`
  }
  return `cap:${health.total_bytes}:${health.free_bytes}`
}

/**
 * Aggregates free and total disk space across library root folders, deduplicating
 * folders that reside on the same filesystem/volume so shared storage is never
 * double-counted.
 */
export function summarizeRootFolderSpace(rootFolders: LibraryRootFolder[]): DiskSpaceSummary | null {
  const volumes = new Map<string, { freeBytes: number; totalBytes: number }>()

  for (const rf of rootFolders) {
    const h = rf?.health
    if (
      !h ||
      !h.exists ||
      typeof h.free_bytes !== 'number' ||
      typeof h.total_bytes !== 'number' ||
      h.total_bytes <= 0 ||
      h.free_bytes < 0
    ) {
      continue
    }
    const key = volumeKeyForRootFolder(rf)
    if (!volumes.has(key)) {
      volumes.set(key, {
        freeBytes: Math.min(h.free_bytes, h.total_bytes),
        totalBytes: h.total_bytes,
      })
    }
  }

  if (volumes.size === 0) return null

  let freeBytes = 0
  let totalBytes = 0
  for (const vol of volumes.values()) {
    freeBytes += vol.freeBytes
    totalBytes += vol.totalBytes
  }
  const usedBytes = Math.max(0, totalBytes - freeBytes)
  const usedPct = Math.min(100, Math.max(0, Math.round((usedBytes / totalBytes) * 100)))

  return {
    freeBytes,
    totalBytes,
    usedBytes,
    usedPct,
    volumeCount: volumes.size,
  }
}

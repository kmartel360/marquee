import { apiFetch } from '@/lib/api'

export interface SearchVersionTarget {
  id: string
  library_id: string
  label: string
}

export interface SearchLibraryItem {
  id: string
  media_type: string
  tmdb_id: number | null
  title: string
  year: number | null
  overview: string | null
  poster_url: string | null
  versions: SearchVersionTarget[]
}

export interface DiscoverSearchItem {
  tmdb_id: number
  media_type: 'movies' | 'tv' | string
  title: string
  year: number | null
  overview: string | null
  poster_url: string | null
  backdrop_url: string | null
  vote_average: number | null
  library_item_id: string | null
}

export interface UnifiedSearchResponse {
  query: string
  tmdb_configured: boolean
  tmdb_error: string | null
  library: SearchLibraryItem[]
  discover: DiscoverSearchItem[]
}

export interface LibraryRootFolderOption {
  id: string
  path: string
  is_default: boolean
}

export interface SearchLibraryOption {
  id: string
  name: string
  media_type: string
  default_tier: string
  default_quality_profile_id?: string | null
  default_quality_profile_name?: string | null
  default_monitor_preset?: string
  default_minimum_availability?: string
  default_use_season_folders?: boolean
  default_tags?: string[]
  enabled?: boolean
  root_folders?: LibraryRootFolderOption[]
}

export interface QualityProfileOption {
  id: string
  name: string
  media_type: string
  cutoff_quality: string
  upgrade_allowed: boolean
}

export const MINIMUM_AVAILABILITY_OPTIONS = [
  { value: 'announced', label: 'Announced' },
  { value: 'in_cinemas', label: 'In Cinemas' },
  { value: 'released', label: 'Released' },
] as const

export const MONITOR_PRESET_OPTIONS = [
  { value: 'all', label: 'All Episodes' },
  { value: 'future', label: 'Future Episodes' },
  { value: 'missing', label: 'Missing Episodes' },
  { value: 'existing', label: 'Existing Episodes' },
  { value: 'first_season', label: 'First Season' },
  { value: 'latest_season', label: 'Latest Season' },
  { value: 'pilot', label: 'Pilot Only' },
  { value: 'none', label: 'None (Unmonitored)' },
] as const

export const SERIES_TYPE_OPTIONS = [
  { value: 'standard', label: 'Standard' },
  { value: 'daily', label: 'Daily' },
  { value: 'anime', label: 'Anime' },
] as const

export async function unifiedSearch(
  query: string,
  options: { mediaType?: string; limit?: number; signal?: AbortSignal } = {},
): Promise<UnifiedSearchResponse> {
  const params = new URLSearchParams()
  params.set('q', query)
  if (options.mediaType && options.mediaType !== 'all') {
    params.set('media_type', options.mediaType)
  }
  if (options.limit) {
    params.set('limit', String(options.limit))
  }
  return apiFetch<UnifiedSearchResponse>(`/api/v1/library/search?${params.toString()}`, {
    signal: options.signal,
  })
}

export function mediaTypeLabel(mediaType: string): string {
  switch (mediaType) {
    case 'movies':
      return 'Movie'
    case 'tv':
      return 'TV'
    case 'anime':
      return 'Anime'
    case 'music':
      return 'Music'
    case 'audiobooks':
      return 'Audiobook'
    case 'books':
      return 'Book'
    default:
      return mediaType
  }
}

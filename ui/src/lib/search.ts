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

export interface SearchLibraryOption {
  id: string
  name: string
  media_type: string
  default_tier: string
}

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

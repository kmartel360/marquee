export interface QualityTierConfig {
  name: string
  allowed: boolean
  min_mb_per_min: number | null
  max_mb_per_min: number | null
  group?: string | null
}

export interface SimpleProfileConfig {
  enabled: boolean
  codec: 'any' | 'h264' | 'h265' | 'h264_only'
  language: 'english_prefer' | 'english_only' | 'original' | 'any'
  prefer_hdr: boolean
  avoid_incompatible: boolean
  prefer_surround: boolean
  block_junk: boolean
  block_known_bad_groups: boolean
  avoid_groups: string[]
  prefer_groups: string[]
}

export interface BadGroupsFeed {
  source: 'trash' | 'dictionarry' | 'both' | 'custom' | string
  custom_url: string | null
  groups: string[]
  last_synced_at: string | null
  last_error: string | null
}

export function defaultSimpleProfileConfig(source?: string): SimpleProfileConfig {
  const isExternal = source === 'profilarr' || source === 'trash'
  return {
    enabled: !isExternal,
    codec: 'any',
    language: 'english_prefer',
    prefer_hdr: true,
    avoid_incompatible: true,
    prefer_surround: false,
    block_junk: true,
    block_known_bad_groups: true,
    avoid_groups: [],
    prefer_groups: [],
  }
}

export interface QualityProfile {
  id: string
  name: string
  media_type: string
  upgrade_allowed: boolean
  cutoff_quality: string
  min_format_score: number
  cutoff_format_score: number
  min_upgrade_increment: number
  qualities: QualityTierConfig[]
  format_scores: Record<string, number>
  source: string
  external_id: string | null
  simple_config?: SimpleProfileConfig | null
}

export interface FormatCondition {
  name: string
  condition_type: string
  pattern: string
  negate: boolean
  required: boolean
}

export interface CustomFormat {
  id: string
  name: string
  description: string | null
  category: string
  include_when_renaming: boolean
  conditions: FormatCondition[]
  source: string
  external_id: string | null
}

export interface TierSizeLimit {
  name: string
  min_mb_per_min: number
  max_mb_per_min: number | null
}

export interface GlobalSizeLimits {
  preset: string
  tiers: TierSizeLimit[]
}

export interface MatchedFormat {
  id: string
  name: string
  score: number
}

export interface ProfileOutcomeSummary {
  narrative: string
  will_download: string[]
  will_block: string[]
  upgrade_story: string
}

export interface SimulatedReleaseVerdict {
  label: string
  raw_title: string
  quality: string
  quality_label: string
  size_gb: number
  accepted: boolean
  custom_format_score: number
  matched_formats: MatchedFormat[]
  rejection_reasons: string[]
  rank: number | null
  is_best_pick: boolean
}

export interface SimulationResponse {
  summary: ProfileOutcomeSummary
  best_pick: SimulatedReleaseVerdict | null
  releases: SimulatedReleaseVerdict[]
}

export interface SyncSource {
  id: string
  name: string
  kind: string
  repo_url: string
  branch: string
  media_type: string
  enabled: boolean
  last_synced_at: string | null
  last_status: string | null
  last_error: string | null
}

export interface SyncSummary {
  kind: string
  formats_synced: number
  profiles_synced: number
  warnings: string[]
}

export interface CatalogProfileEntry {
  name: string
  slug: string
  download_url: string
  kind: string
  media_type: string
  already_imported: boolean
}

export interface StanceOption {
  key: 'never' | 'avoid' | 'ignore' | 'prefer' | 'top'
  label: string
  score: number
}

export const STANCES: StanceOption[] = [
  { key: 'never', label: 'Never', score: -10000 },
  { key: 'avoid', label: 'Avoid', score: -1000 },
  { key: 'ignore', label: 'Ignore', score: 0 },
  { key: 'prefer', label: 'Prefer', score: 500 },
  { key: 'top', label: 'Top Priority', score: 1800 },
]

export function scoreToStance(score: number): StanceOption['key'] {
  if (score <= -5000) return 'never'
  if (score < 0) return 'avoid'
  if (score === 0) return 'ignore'
  if (score < 1200) return 'prefer'
  return 'top'
}

export const CATEGORY_ORDER = [
  'junk',
  'video_hdr',
  'audio',
  'release_groups',
  'streaming',
  'editions',
  'other',
] as const

export const CATEGORY_LABELS: Record<string, string> = {
  junk: 'Junk Protection',
  video_hdr: 'Video & HDR',
  audio: 'Audio',
  release_groups: 'Release Groups',
  streaming: 'Streaming Services',
  editions: 'Editions & Cuts',
  other: 'Other Formats',
}

export function qualityDisplayLabel(canonical: string): string {
  switch (canonical) {
    case 'Remux-2160p':
      return '4K Remux'
    case 'Bluray-2160p':
      return '4K Blu-ray'
    case 'WEBDL-2160p':
      return '4K WEB-DL'
    case 'WEBRip-2160p':
      return '4K WEBRip'
    case 'Remux-1080p':
      return '1080p Remux'
    case 'Bluray-1080p':
      return '1080p Blu-ray'
    case 'WEBDL-1080p':
      return '1080p WEB-DL'
    case 'WEBRip-1080p':
      return '1080p WEBRip'
    case 'Bluray-720p':
      return '720p Blu-ray'
    case 'WEBDL-720p':
      return '720p WEB-DL'
    case 'WEBRip-720p':
      return '720p WEBRip'
    case 'HDTV-1080p':
      return '1080p HDTV'
    case 'HDTV-720p':
      return '720p HDTV'
    case 'SD':
      return 'SD / DVD'
    case 'Telesync':
      return 'Telesync / Screener'
    case 'CAM':
      return 'CAM / Workprint'
    default:
      return canonical
  }
}

export function formatSizeFromMbMin(mbPerMin: number | null, mins: number): string {
  if (mbPerMin === null || mbPerMin === undefined) return 'Unlimited'
  const totalMb = mbPerMin * mins
  if (totalMb >= 1024) {
    return `${(totalMb / 1024).toFixed(1)} GB`
  }
  return `${Math.round(totalMb)} MB`
}

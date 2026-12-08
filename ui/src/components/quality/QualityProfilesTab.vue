<script setup lang="ts">
import {
  Check,
  ChevronDown,
  ChevronRight,
  FlaskConical,
  Plus,
  RefreshCw,
  Save,
  Search,
  ShieldAlert,
  Sparkles,
  Trash2,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'
import { formatDateTime } from '@/lib/format'
import {
  type BadGroupsFeed,
  CATEGORY_LABELS,
  CATEGORY_ORDER,
  type CustomFormat,
  type GlobalSizeLimits,
  type QualityProfile,
  STANCES,
  type SimpleProfileConfig,
  type SimulationResponse,
  defaultSimpleProfileConfig,
  formatSizeFromMbMin,
  qualityDisplayLabel,
  scoreToStance,
} from '@/lib/quality'

const props = defineProps<{
  mode: 'simple' | 'advanced'
  profiles: QualityProfile[]
  formats: CustomFormat[]
  sizeLimits: GlobalSizeLimits
  initialProfileId?: string | null
}>()

const emit = defineEmits<{
  reload: []
  openCatalog: []
  notify: [message: string]
  error: [message: string]
}>()

const { t, locale } = useI18n()

const selectedId = ref<string>('')
const draft = ref<QualityProfile | null>(null)
const dirty = ref(false)
const saving = ref(false)
const showRawScores = ref(false)
const profileSearch = ref('')
const profilesExpanded = ref(false)

// Step 2 Custom Format filtering & collapsible category accordions
type FormatFilterMode = 'active' | 'preferred' | 'blocked' | 'all'
const formatSearch = ref('')
const formatFilter = ref<FormatFilterMode>('active')
const expandedGroups = ref<Record<string, boolean>>({})

// Live Simulator state
const simulation = ref<SimulationResponse | null>(null)
const simulating = ref(false)
const customReleaseTitle = ref('')
const customSizeGb = ref('14')
const simRuntimeMins = ref(120)

// New Profile modal/card
const showNewProfile = ref(false)
const newProfileName = ref('')
const newProfileMediaType = ref<'movies' | 'tv' | 'anime' | 'any'>('movies')
const newProfilePreset = ref('movie_1080p')

// Simple Lifecycle Mode — Community Bad-Groups Feed & Group Chip inputs
const badGroupsFeed = ref<BadGroupsFeed>({
  source: 'trash',
  custom_url: null,
  groups: [],
  last_synced_at: null,
  last_error: null,
})
const badGroupsSource = ref<string>('trash')
const badGroupsCustomUrl = ref<string>('')
const refreshingBadGroups = ref(false)
const avoidGroupInput = ref('')
const preferGroupInput = ref('')

// Canonical tiers ordered highest -> lowest (matches backend CANONICAL_QUALITIES)
const CANONICAL_ORDER = [
  'Remux-2160p',
  'Bluray-2160p',
  'WEBDL-2160p',
  'WEBRip-2160p',
  'Remux-1080p',
  'Bluray-1080p',
  'WEBDL-1080p',
  'WEBRip-1080p',
  'Bluray-720p',
  'WEBDL-720p',
  'WEBRip-720p',
  'HDTV-1080p',
  'HDTV-720p',
  'SD',
  'Telesync',
  'CAM',
] as const

interface LifecycleStage {
  id: string
  label: string
  shortLabel: string
  hint: string
  /** Canonical tier representing this stage as a Start or Target */
  canonical: string
  /** All canonical tiers grouped into this stage (ordered highest -> lowest) */
  tiers: string[]
}

const MOVIE_STAGES: LifecycleStage[] = [
  {
    id: 'cam',
    label: 'CAM / Workprint',
    shortLabel: 'CAM / WP',
    hint: 'Rough theater / workprint rips',
    canonical: 'CAM',
    tiers: ['CAM'],
  },
  {
    id: 'telesync',
    label: 'Telesync / Screener',
    shortLabel: 'TS / Screener',
    hint: 'TS, TC, DVDSCR early leaks',
    canonical: 'Telesync',
    tiers: ['Telesync'],
  },
  {
    id: 'sd',
    label: 'SD / DVD',
    shortLabel: 'SD / DVD',
    hint: '480p / DVD releases',
    canonical: 'SD',
    tiers: ['SD'],
  },
  {
    id: '720p',
    label: '720p HD',
    shortLabel: '720p',
    hint: '720p WEB / Blu-ray / HDTV',
    canonical: 'WEBDL-720p',
    tiers: ['Bluray-720p', 'WEBDL-720p', 'WEBRip-720p', 'HDTV-720p'],
  },
  {
    id: '1080p_web',
    label: '1080p WEB-DL',
    shortLabel: '1080p WEB',
    hint: 'Streaming release (Netflix, Apple, Amazon)',
    canonical: 'WEBDL-1080p',
    tiers: ['WEBDL-1080p', 'WEBRip-1080p'],
  },
  {
    id: '1080p_bluray',
    label: '1080p Blu-ray',
    shortLabel: '1080p Disc',
    hint: 'Physical disc encode',
    canonical: 'Bluray-1080p',
    tiers: ['Bluray-1080p'],
  },
  {
    id: '4k_web',
    label: '4K WEB-DL',
    shortLabel: '4K WEB',
    hint: '4K HDR streaming release',
    canonical: 'WEBDL-2160p',
    tiers: ['WEBDL-2160p', 'WEBRip-2160p'],
  },
  {
    id: '4k_bluray',
    label: '4K Blu-ray',
    shortLabel: '4K Disc',
    hint: 'UHD Blu-ray encode',
    canonical: 'Bluray-2160p',
    tiers: ['Bluray-2160p'],
  },
  {
    id: '4k_remux',
    label: '4K Remux',
    shortLabel: '4K Remux',
    hint: 'Lossless untouched UHD disc',
    canonical: 'Remux-2160p',
    tiers: ['Remux-2160p'],
  },
]

const TV_STAGES: LifecycleStage[] = [
  {
    id: 'sd_tv',
    label: 'SD / 720p HDTV',
    shortLabel: 'SD / HDTV',
    hint: 'Fastest broadcast capture',
    canonical: 'HDTV-720p',
    tiers: ['HDTV-720p', 'SD'],
  },
  {
    id: '720p_web',
    label: '720p WEB-DL',
    shortLabel: '720p WEB',
    hint: 'Compact 720p streaming',
    canonical: 'WEBDL-720p',
    tiers: ['Bluray-720p', 'WEBDL-720p', 'WEBRip-720p'],
  },
  {
    id: '1080p_hdtv',
    label: '1080p HDTV',
    shortLabel: '1080p TV',
    hint: 'Air-night 1080p broadcast',
    canonical: 'HDTV-1080p',
    tiers: ['HDTV-1080p'],
  },
  {
    id: '1080p_web',
    label: '1080p WEB-DL',
    shortLabel: '1080p WEB',
    hint: 'Clean streaming episode (recommended)',
    canonical: 'WEBDL-1080p',
    tiers: ['WEBDL-1080p', 'WEBRip-1080p'],
  },
  {
    id: '1080p_bluray',
    label: '1080p Blu-ray',
    shortLabel: '1080p Disc',
    hint: 'Season boxset Blu-ray upgrade',
    canonical: 'Bluray-1080p',
    tiers: ['Remux-1080p', 'Bluray-1080p'],
  },
  {
    id: '4k_web',
    label: '4K WEB-DL',
    shortLabel: '4K WEB',
    hint: '4K HDR streaming (Apple TV+, Netflix, HBO)',
    canonical: 'WEBDL-2160p',
    tiers: ['WEBDL-2160p', 'WEBRip-2160p'],
  },
  {
    id: '4k_bluray',
    label: '4K Blu-ray',
    shortLabel: '4K Disc',
    hint: '4K UHD season boxset',
    canonical: 'Bluray-2160p',
    tiers: ['Remux-2160p', 'Bluray-2160p'],
  },
]

interface SimplePreset {
  id: string
  label: string
  desc: string
  startStage: string
  targetStage: string
  media: 'movies' | 'tv'
}

const MOVIE_PRESETS: SimplePreset[] = [
  {
    id: 'movie_asap',
    label: 'Watch ASAP',
    desc: 'CAM → 1080p WEB-DL',
    startStage: 'cam',
    targetStage: '1080p_web',
    media: 'movies',
  },
  {
    id: 'movie_1080p',
    label: '1080p Only',
    desc: '1080p WEB-DL → 1080p Blu-ray',
    startStage: '1080p_web',
    targetStage: '1080p_bluray',
    media: 'movies',
  },
  {
    id: 'movie_4k_only',
    label: '4K Only',
    desc: '4K WEB-DL → 4K Blu-ray',
    startStage: '4k_web',
    targetStage: '4k_bluray',
    media: 'movies',
  },
  {
    id: 'movie_4k_living',
    label: '4K Living Room',
    desc: '1080p WEB-DL → 4K WEB-DL',
    startStage: '1080p_web',
    targetStage: '4k_web',
    media: 'movies',
  },
  {
    id: 'movie_collector',
    label: 'Collector',
    desc: '1080p WEB-DL → 4K Remux',
    startStage: '1080p_web',
    targetStage: '4k_remux',
    media: 'movies',
  },
]

const TV_PRESETS: SimplePreset[] = [
  {
    id: 'tv_airnight',
    label: 'Air-Night Fast',
    desc: '720p WEB / HDTV → 1080p WEB-DL',
    startStage: '720p_web',
    targetStage: '1080p_web',
    media: 'tv',
  },
  {
    id: 'tv_1080p_stream',
    label: '1080p Streaming',
    desc: '1080p WEB-DL only',
    startStage: '1080p_web',
    targetStage: '1080p_web',
    media: 'tv',
  },
  {
    id: 'tv_1080p_archive',
    label: '1080p Archive',
    desc: '1080p WEB-DL → 1080p Blu-ray',
    startStage: '1080p_web',
    targetStage: '1080p_bluray',
    media: 'tv',
  },
  {
    id: 'tv_4k_prestige',
    label: '4K Prestige TV',
    desc: '1080p WEB-DL → 4K WEB-DL',
    startStage: '1080p_web',
    targetStage: '4k_web',
    media: 'tv',
  },
]

const isTvProfile = computed(() => {
  const mt = draft.value?.media_type?.toLowerCase() ?? 'any'
  return mt === 'tv' || mt === 'anime'
})

const activeStages = computed(() => (isTvProfile.value ? TV_STAGES : MOVIE_STAGES))
const activePresets = computed(() => (isTvProfile.value ? TV_PRESETS : MOVIE_PRESETS))
const newProfilePresets = computed(() =>
  newProfileMediaType.value === 'tv' || newProfileMediaType.value === 'anime'
    ? TV_PRESETS
    : MOVIE_PRESETS,
)

watch(newProfileMediaType, (mt) => {
  newProfilePreset.value = mt === 'tv' || mt === 'anime' ? 'tv_airnight' : 'movie_1080p'
})

const isSimpleMode = computed(() => Boolean(draft.value?.simple_config?.enabled))

function ensureSimpleConfig(p: QualityProfile): SimpleProfileConfig {
  if (!p.simple_config) {
    p.simple_config = defaultSimpleProfileConfig(p.source)
  }
  return p.simple_config
}

function stageIndexForTier(stages: LifecycleStage[], tierName: string): number {
  const lower = tierName.toLowerCase()
  const idx = stages.findIndex((s) => s.tiers.some((tier) => tier.toLowerCase() === lower))
  return idx >= 0 ? idx : Math.min(3, stages.length - 1)
}

const currentStartStageId = computed(() => {
  if (!draft.value) return activeStages.value[0].id
  const allowed = draft.value.qualities.filter((q) => q.allowed)
  if (!allowed.length) return activeStages.value[0].id
  // Lowest allowed quality is the last allowed item in canonical highest->lowest order
  const lowestAllowed = allowed[allowed.length - 1]
  let lowestIdx = activeStages.value.length - 1
  for (const q of allowed) {
    const idx = activeStages.value.findIndex((s) =>
      s.tiers.some((tier) => tier.toLowerCase() === q.name.toLowerCase()),
    )
    if (idx >= 0 && idx < lowestIdx) lowestIdx = idx
  }
  const fallback = stageIndexForTier(activeStages.value, lowestAllowed.name)
  return activeStages.value[Math.min(lowestIdx, fallback)]?.id ?? activeStages.value[0].id
})

const currentTargetStageId = computed(() => {
  if (!draft.value) return activeStages.value[activeStages.value.length - 1].id
  const idx = stageIndexForTier(activeStages.value, draft.value.cutoff_quality)
  return activeStages.value[idx]?.id ?? activeStages.value[0].id
})

function applyLifecycleRangeToQualities(
  qualities: QualityProfile['qualities'],
  stages: LifecycleStage[],
  startStageId: string,
  targetStageId: string,
): { qualities: QualityProfile['qualities']; cutoff: string } {
  let startIdx = stages.findIndex((s) => s.id === startStageId)
  let targetIdx = stages.findIndex((s) => s.id === targetStageId)
  if (startIdx < 0) startIdx = 0
  if (targetIdx < 0) targetIdx = stages.length - 1
  if (startIdx > targetIdx) {
    targetIdx = startIdx
  }

  const allowedSet = new Set<string>()
  for (let i = startIdx; i <= targetIdx; i++) {
    for (const tier of stages[i].tiers) {
      allowedSet.add(tier.toLowerCase())
    }
  }

  const nextQualities = qualities.map((q) => ({
    ...q,
    allowed: allowedSet.has(q.name.toLowerCase()),
  }))

  // Ensure any canonical tiers missing from the profile are present
  for (const name of CANONICAL_ORDER) {
    if (!nextQualities.some((q) => q.name.toLowerCase() === name.toLowerCase())) {
      nextQualities.push({
        name,
        allowed: allowedSet.has(name.toLowerCase()),
        min_mb_per_min: null,
        max_mb_per_min: null,
      })
    }
  }

  return {
    qualities: nextQualities,
    cutoff: stages[targetIdx].canonical,
  }
}

function applyLifecycleRange(startStageId: string, targetStageId: string) {
  if (!draft.value) return
  const stages = activeStages.value
  const res = applyLifecycleRangeToQualities(
    draft.value.qualities,
    stages,
    startStageId,
    targetStageId,
  )
  draft.value.qualities = res.qualities
  draft.value.cutoff_quality = res.cutoff
  dirty.value = true
  scheduleSimulation()
}

function onStartStageChange(nextStart: string) {
  const stages = activeStages.value
  const sIdx = stages.findIndex((s) => s.id === nextStart)
  const tIdx = stages.findIndex((s) => s.id === currentTargetStageId.value)
  const effectiveTarget = sIdx > tIdx ? nextStart : currentTargetStageId.value
  applyLifecycleRange(nextStart, effectiveTarget)
}

function onTargetStageChange(nextTarget: string) {
  const stages = activeStages.value
  const sIdx = stages.findIndex((s) => s.id === currentStartStageId.value)
  const tIdx = stages.findIndex((s) => s.id === nextTarget)
  const effectiveStart = tIdx < sIdx ? nextTarget : currentStartStageId.value
  applyLifecycleRange(effectiveStart, nextTarget)
}

function applySimplePreset(preset: SimplePreset) {
  if (!draft.value) return
  draft.value.upgrade_allowed = preset.startStage !== preset.targetStage
  applyLifecycleRange(preset.startStage, preset.targetStage)
}

function stageState(stageId: string): 'blocked' | 'start' | 'upgrade' | 'target' | 'single' {
  const stages = activeStages.value
  const idx = stages.findIndex((s) => s.id === stageId)
  const sIdx = stages.findIndex((s) => s.id === currentStartStageId.value)
  const tIdx = stages.findIndex((s) => s.id === currentTargetStageId.value)
  if (idx < sIdx || idx > tIdx) return 'blocked'
  if (sIdx === tIdx && idx === sIdx) return 'single'
  if (idx === sIdx) return 'start'
  if (idx === tIdx) return 'target'
  return 'upgrade'
}

function onStagePillClick(stageId: string) {
  const stages = activeStages.value
  const idx = stages.findIndex((s) => s.id === stageId)
  const sIdx = stages.findIndex((s) => s.id === currentStartStageId.value)
  const tIdx = stages.findIndex((s) => s.id === currentTargetStageId.value)
  if (idx < sIdx) {
    applyLifecycleRange(stageId, currentTargetStageId.value)
  } else if (idx > tIdx) {
    applyLifecycleRange(currentStartStageId.value, stageId)
  } else if (idx === sIdx && sIdx < tIdx) {
    applyLifecycleRange(stages[sIdx + 1].id, currentTargetStageId.value)
  } else if (idx === tIdx && tIdx > sIdx) {
    applyLifecycleRange(currentStartStageId.value, stages[tIdx - 1].id)
  } else {
    applyLifecycleRange(stageId, stageId)
  }
}

function addGroupChip(listKey: 'avoid_groups' | 'prefer_groups') {
  if (!draft.value) return
  const cfg = ensureSimpleConfig(draft.value)
  const raw = listKey === 'avoid_groups' ? avoidGroupInput.value : preferGroupInput.value
  const entries = raw
    .split(/[,\s]+/)
    .map((s) => s.trim())
    .filter(Boolean)
  if (!entries.length) return
  for (const name of entries) {
    if (!cfg[listKey].some((g) => g.toLowerCase() === name.toLowerCase())) {
      cfg[listKey].push(name)
    }
  }
  if (listKey === 'avoid_groups') avoidGroupInput.value = ''
  else preferGroupInput.value = ''
  dirty.value = true
  scheduleSimulation()
}

function removeGroupChip(listKey: 'avoid_groups' | 'prefer_groups', name: string) {
  if (!draft.value) return
  const cfg = ensureSimpleConfig(draft.value)
  cfg[listKey] = cfg[listKey].filter((g) => g !== name)
  dirty.value = true
  scheduleSimulation()
}

async function loadBadGroupsFeed() {
  try {
    const feed = await apiFetch<BadGroupsFeed>('/api/v1/quality/bad-groups')
    badGroupsFeed.value = feed
    badGroupsSource.value = feed.source || 'trash'
    badGroupsCustomUrl.value = feed.custom_url ?? ''
  } catch {
    // Non-fatal; fallback stays displayed
  }
}

async function onBadGroupsSourceChange() {
  if (badGroupsSource.value === 'custom' && !badGroupsCustomUrl.value.trim()) {
    return
  }
  await saveAndRefreshBadGroups()
}

async function saveAndRefreshBadGroups() {
  refreshingBadGroups.value = true
  try {
    const feed = await apiFetch<BadGroupsFeed>('/api/v1/quality/bad-groups', {
      method: 'PUT',
      body: JSON.stringify({
        source: badGroupsSource.value,
        custom_url: badGroupsSource.value === 'custom' ? badGroupsCustomUrl.value.trim() : null,
        refresh: true,
      }),
    })
    badGroupsFeed.value = feed
    if (feed.last_error) {
      emit('error', t('qualityProfiles.blocklistSyncWarning', { error: feed.last_error }))
    } else {
      emit('notify', t('qualityProfiles.syncedBadGroups', { count: feed.groups.length }))
    }
    void runSimulation()
  } catch (err) {
    emit('error', formatApiError(err, 'qualityProfiles.updateBadGroupsFailed'))
  } finally {
    refreshingBadGroups.value = false
  }
}

async function refreshBadGroupsNow() {
  refreshingBadGroups.value = true
  try {
    const feed = await apiFetch<BadGroupsFeed>('/api/v1/quality/bad-groups/refresh', {
      method: 'POST',
    })
    badGroupsFeed.value = feed
    if (feed.last_error) {
      emit('error', t('qualityProfiles.blocklistSyncWarning', { error: feed.last_error }))
    } else {
      emit('notify', t('qualityProfiles.refreshedBadGroups', { count: feed.groups.length }))
    }
    void runSimulation()
  } catch (err) {
    emit('error', formatApiError(err, 'qualityProfiles.refreshBadGroupsFailed'))
  } finally {
    refreshingBadGroups.value = false
  }
}

onMounted(() => {
  void loadBadGroupsFeed()
})

// New Custom Format (Advanced)
const showNewFormat = ref(false)
const newFormatName = ref('')
const newFormatDesc = ref('')
const newFormatType = ref('release_title')
const newFormatPattern = ref('')
const newFormatNegate = ref(false)
const newFormatIncludeWhenRenaming = ref(false)
const togglingFormatId = ref<string | null>(null)
const editingLimitsTier = ref<string | null>(null)

const modeProfiles = computed(() =>
  props.profiles.filter((p) =>
    props.mode === 'simple' ? Boolean(p.simple_config?.enabled) : !p.simple_config?.enabled,
  ),
)

const filteredProfiles = computed(() => {
  const q = profileSearch.value.trim().toLowerCase()
  if (!q) return modeProfiles.value
  return modeProfiles.value.filter(
    (p) => p.name.toLowerCase().includes(q) || p.source.toLowerCase().includes(q),
  )
})

function cloneProfile(p: QualityProfile): QualityProfile {
  const cloned = JSON.parse(JSON.stringify(p)) as QualityProfile
  if (!cloned.simple_config) {
    cloned.simple_config = defaultSimpleProfileConfig(cloned.source)
  }
  return cloned
}

watch(
  [modeProfiles, () => props.initialProfileId],
  ([list, initId]) => {
    if (!list.length) {
      selectedId.value = ''
      draft.value = null
      simulation.value = null
      profilesExpanded.value = false
      return
    }
    if (list.length <= 4 && !selectedId.value) {
      profilesExpanded.value = true
    } else if (list.length > 4 && !selectedId.value) {
      profilesExpanded.value = false
    }
    const requested = initId ? list.find((p) => p.id === initId) : undefined
    const existing = list.find((p) => p.id === selectedId.value)
    const target = requested ?? existing ?? list[0]
    selectedId.value = target.id
    if (!dirty.value || requested) {
      draft.value = cloneProfile(target)
      dirty.value = false
      const activeCount = Object.values(target.format_scores).filter((s) => s !== 0).length
      if (Object.keys(expandedGroups.value).length === 0) {
        formatFilter.value = activeCount > 0 ? 'active' : 'all'
        resetExpandedGroupsForCount(activeCount)
      }
      void runSimulation()
    }
  },
  { immediate: true, deep: true },
)

function selectProfile(p: QualityProfile) {
  selectedId.value = p.id
  draft.value = cloneProfile(p)
  dirty.value = false
  formatSearch.value = ''
  if (modeProfiles.value.length > 4) {
    profilesExpanded.value = false
  }
  const activeCount = Object.values(p.format_scores).filter((s) => s !== 0).length
  formatFilter.value = activeCount > 0 ? 'active' : 'all'
  resetExpandedGroupsForCount(activeCount)
  void runSimulation()
}

function selectProfileById(id: string) {
  const found = modeProfiles.value.find((p) => p.id === id)
  if (found) selectProfile(found)
}

function discardChanges() {
  const original = modeProfiles.value.find((p) => p.id === selectedId.value)
  if (!original) return
  draft.value = cloneProfile(original)
  dirty.value = false
  void runSimulation()
}

function formatMediaType(mt: string): string {
  switch (mt.toLowerCase()) {
    case 'tv':
      return t('common.mediaTypes.tv')
    case 'movies':
      return t('common.movies')
    case 'anime':
      return t('common.anime')
    default:
      return t('qualitySaved.mediaMoviesAndTv')
  }
}

function resetExpandedGroupsForCount(activeCount: number) {
  // Keep built-in / small profiles expanded; collapse large Profilarr profiles by default
  // so the page stays compact and scannable instead of a 12,000px wall.
  const defaultOpen = activeCount <= 15
  const next: Record<string, boolean> = {}
  for (const cat of CATEGORY_ORDER) {
    next[cat] = defaultOpen
  }
  expandedGroups.value = next
}

let simTimer: ReturnType<typeof setTimeout> | null = null
function scheduleSimulation() {
  if (simTimer) clearTimeout(simTimer)
  simTimer = setTimeout(() => {
    void runSimulation()
  }, 180)
}

async function runSimulation() {
  if (!draft.value) return
  simulating.value = true
  try {
    const parsedGb = Number(customSizeGb.value)
    simulation.value = await apiFetch<SimulationResponse>('/api/v1/quality/simulate', {
      method: 'POST',
      body: JSON.stringify({
        draft_profile: draft.value,
        custom_release_title: customReleaseTitle.value.trim() || null,
        custom_size_gb: Number.isFinite(parsedGb) && parsedGb > 0 ? parsedGb : null,
        runtime_mins: simRuntimeMins.value,
      }),
    })
  } catch (err) {
    emit('error', formatApiError(err, 'qualityProfiles.simulationFailed'))
  } finally {
    simulating.value = false
  }
}

function toggleTierAllowed(idx: number) {
  if (!draft.value) return
  const tier = draft.value.qualities[idx]
  if (tier.allowed) {
    const otherAllowed = draft.value.qualities.filter((q, i) => i !== idx && q.allowed)
    if (otherAllowed.length === 0) {
      emit('error', t('qualityProfiles.minOneTierError'))
      return
    }
    tier.allowed = false
    if (draft.value.cutoff_quality === tier.name) {
      draft.value.cutoff_quality = otherAllowed[0].name
    }
  } else {
    tier.allowed = true
  }
  dirty.value = true
  scheduleSimulation()
}

function setCutoff(name: string) {
  if (!draft.value) return
  const tier = draft.value.qualities.find((q) => q.name === name)
  if (tier && !tier.allowed) {
    tier.allowed = true
  }
  draft.value.cutoff_quality = name
  dirty.value = true
  scheduleSimulation()
}

function setFormatScore(cfId: string, score: number) {
  if (!draft.value) return
  if (score === 0) {
    delete draft.value.format_scores[cfId]
  } else {
    draft.value.format_scores[cfId] = score
  }
  dirty.value = true
  scheduleSimulation()
}

function getFormatScore(cfId: string): number {
  return draft.value?.format_scores[cfId] ?? 0
}

function tierSizeHint(tier: QualityProfile['qualities'][number]): {
  label: string
  isOverride: boolean
} {
  const globalLim = props.sizeLimits.tiers.find((lim) => lim.name === tier.name)
  const hasOverride = tier.min_mb_per_min !== null || tier.max_mb_per_min !== null
  const effMin = tier.min_mb_per_min ?? globalLim?.min_mb_per_min ?? 0
  const effMax = tier.max_mb_per_min !== null ? tier.max_mb_per_min : (globalLim?.max_mb_per_min ?? null)
  if (!hasOverride && !globalLim) {
    return { label: '', isOverride: false }
  }
  return {
    label: `${formatSizeFromMbMin(effMin, 120)} – ${formatSizeFromMbMin(effMax, 120)}`,
    isOverride: hasOverride,
  }
}

function updateTierLimit(idx: number, field: 'min_mb_per_min' | 'max_mb_per_min', raw: string) {
  if (!draft.value) return
  const trimmed = raw.trim()
  if (trimmed === '') {
    draft.value.qualities[idx][field] = null
  } else {
    const parsed = Number(trimmed)
    if (Number.isFinite(parsed) && parsed >= 0) {
      draft.value.qualities[idx][field] = parsed
    }
  }
  dirty.value = true
  scheduleSimulation()
}

function updateTierGroup(idx: number, raw: string) {
  if (!draft.value) return
  const trimmed = raw.trim()
  draft.value.qualities[idx].group = trimmed ? trimmed : null
  dirty.value = true
  scheduleSimulation()
}

function resetTierLimits(idx: number) {
  if (!draft.value) return
  draft.value.qualities[idx].min_mb_per_min = null
  draft.value.qualities[idx].max_mb_per_min = null
  dirty.value = true
  scheduleSimulation()
}

const activeFormatCount = computed(() => {
  if (!draft.value) return 0
  return props.formats.filter((f) => getFormatScore(f.id) !== 0).length
})

const preferredFormatCount = computed(() => {
  if (!draft.value) return 0
  return props.formats.filter((f) => getFormatScore(f.id) > 0).length
})

const blockedFormatCount = computed(() => {
  if (!draft.value) return 0
  return props.formats.filter((f) => getFormatScore(f.id) < 0).length
})

const groupedFormats = computed(() => {
  const q = formatSearch.value.trim().toLowerCase()
  const groups: {
    key: string
    label: string
    items: CustomFormat[]
    preferredCount: number
    blockedCount: number
  }[] = []
  for (const cat of CATEGORY_ORDER) {
    const items = props.formats
      .filter((f) => (f.category || 'other') === cat)
      .filter((f) => {
        const score = getFormatScore(f.id)
        if (formatFilter.value === 'active' && score === 0) return false
        if (formatFilter.value === 'preferred' && score <= 0) return false
        if (formatFilter.value === 'blocked' && score >= 0) return false
        if (q) {
          return (
            f.name.toLowerCase().includes(q) ||
            (f.description?.toLowerCase().includes(q) ?? false)
          )
        }
        return true
      })
      .sort((a, b) => {
        const sa = getFormatScore(a.id)
        const sb = getFormatScore(b.id)
        const absDiff = Math.abs(sb) - Math.abs(sa)
        if (absDiff !== 0) return absDiff
        if (sb !== sa) return sb - sa
        return a.name.localeCompare(b.name)
      })
    if (items.length > 0) {
      groups.push({
        key: cat,
        label: CATEGORY_LABELS[cat] ?? cat,
        items,
        preferredCount: items.filter((f) => getFormatScore(f.id) > 0).length,
        blockedCount: items.filter((f) => getFormatScore(f.id) < 0).length,
      })
    }
  }
  return groups
})

function isGroupExpanded(key: string): boolean {
  if (formatSearch.value.trim().length > 0) return true
  return Boolean(expandedGroups.value[key])
}

function toggleGroup(key: string) {
  expandedGroups.value = {
    ...expandedGroups.value,
    [key]: !isGroupExpanded(key),
  }
}

const allGroupsExpanded = computed(
  () => groupedFormats.value.length > 0 && groupedFormats.value.every((g) => isGroupExpanded(g.key)),
)

function toggleAllGroups() {
  const nextState = !allGroupsExpanded.value
  const next: Record<string, boolean> = { ...expandedGroups.value }
  for (const g of groupedFormats.value) {
    next[g.key] = nextState
  }
  expandedGroups.value = next
}

function profileCardTargetLabel(p: QualityProfile): string {
  const allowed = p.qualities.filter((q) => q.allowed)
  if (!allowed.length) return t('qualityProfiles.noQualities')
  const highest = qualityDisplayLabel(allowed[0].name)
  const lowest = allowed[allowed.length - 1].name
  if (
    allowed.length > 1 &&
    p.cutoff_quality.toLowerCase() === lowest.toLowerCase() &&
    !p.simple_config?.enabled &&
    p.cutoff_format_score > 0
  ) {
    return t('qualityProfiles.upToTier', { tier: highest })
  }
  return t('qualityProfiles.targetTier', { tier: qualityDisplayLabel(p.cutoff_quality) })
}

async function saveProfile() {
  if (!draft.value) return
  saving.value = true
  try {
    await apiFetch(`/api/v1/quality/profiles/${draft.value.id}`, {
      method: 'PUT',
      body: JSON.stringify({
        name: draft.value.name,
        media_type: draft.value.media_type,
        upgrade_allowed: draft.value.upgrade_allowed,
        cutoff_quality: draft.value.cutoff_quality,
        min_format_score: draft.value.min_format_score,
        cutoff_format_score: draft.value.simple_config?.enabled
          ? 0
          : draft.value.cutoff_format_score,
        min_upgrade_increment: draft.value.min_upgrade_increment,
        qualities: draft.value.qualities,
        format_scores: draft.value.format_scores,
        simple_config: draft.value.simple_config ?? defaultSimpleProfileConfig(draft.value.source),
      }),
    })
    dirty.value = false
    emit('notify', t('qualityProfiles.savedProfileNotice', { name: draft.value.name }))
    emit('reload')
  } catch (err) {
    emit('error', formatApiError(err, 'qualityProfiles.saveProfileFailed'))
  } finally {
    saving.value = false
  }
}

async function createNewProfile() {
  if (!newProfileName.value.trim()) return
  saving.value = true
  try {
    const isTv = newProfileMediaType.value === 'tv' || newProfileMediaType.value === 'anime'
    const stages = isTv ? TV_STAGES : MOVIE_STAGES
    const presets = isTv ? TV_PRESETS : MOVIE_PRESETS
    const chosen = presets.find((p) => p.id === newProfilePreset.value) ?? presets[0]
    const baseTiers = CANONICAL_ORDER.map((name) => ({
      name,
      allowed: false,
      min_mb_per_min: null,
      max_mb_per_min: null,
    }))
    const { qualities, cutoff } = applyLifecycleRangeToQualities(
      baseTiers,
      stages,
      chosen.startStage,
      chosen.targetStage,
    )
    const simpleCfg: SimpleProfileConfig = {
      ...defaultSimpleProfileConfig('custom'),
      enabled: props.mode === 'simple',
    }
    const created = await apiFetch<QualityProfile>('/api/v1/quality/profiles', {
      method: 'POST',
      body: JSON.stringify({
        name: newProfileName.value.trim(),
        media_type: newProfileMediaType.value,
        upgrade_allowed: chosen.startStage !== chosen.targetStage,
        cutoff_quality: cutoff,
        min_format_score: 0,
        cutoff_format_score: simpleCfg.enabled ? 0 : 10000,
        min_upgrade_increment: 1,
        qualities,
        format_scores: {},
        simple_config: simpleCfg,
      }),
    })
    showNewProfile.value = false
    newProfileName.value = ''
    selectedId.value = created.id
    draft.value = cloneProfile(created)
    dirty.value = false
    emit('notify', t('qualityProfiles.createdProfileNotice', { name: created.name }))
    emit('reload')
  } catch (err) {
    emit('error', formatApiError(err, 'qualityProfiles.createProfileFailed'))
  } finally {
    saving.value = false
  }
}

async function quickCreateStarter(
  name: string,
  mediaType: 'movies' | 'tv',
  presetId: string,
) {
  newProfileName.value = name
  newProfileMediaType.value = mediaType
  newProfilePreset.value = presetId
  await createNewProfile()
}

async function deleteActiveProfile() {
  if (!draft.value) return
  const target = draft.value
  saving.value = true
  try {
    await apiFetch(`/api/v1/quality/profiles/${target.id}`, { method: 'DELETE' })
    dirty.value = false
    selectedId.value = ''
    emit('notify', t('qualityProfiles.deletedProfileNotice', { name: target.name }))
    emit('reload')
  } catch (err) {
    emit('error', formatApiError(err, 'qualityProfiles.deleteProfileFailed'))
  } finally {
    saving.value = false
  }
}

async function createCustomFormat() {
  if (!newFormatName.value.trim() || !newFormatPattern.value.trim()) return
  saving.value = true
  try {
    await apiFetch('/api/v1/quality/formats', {
      method: 'POST',
      body: JSON.stringify({
        name: newFormatName.value.trim(),
        description: newFormatDesc.value.trim() || null,
        include_when_renaming: newFormatIncludeWhenRenaming.value,
        conditions: [
          {
            name: newFormatName.value.trim(),
            condition_type: newFormatType.value,
            pattern: newFormatPattern.value.trim(),
            negate: newFormatNegate.value,
            required: true,
          },
        ],
      }),
    })
    newFormatName.value = ''
    newFormatDesc.value = ''
    newFormatPattern.value = ''
    newFormatNegate.value = false
    newFormatIncludeWhenRenaming.value = false
    showNewFormat.value = false
    emit('notify', t('qualityProfiles.createdFormatNotice'))
    emit('reload')
  } catch (err) {
    emit('error', formatApiError(err, 'qualityProfiles.createFormatFailed'))
  } finally {
    saving.value = false
  }
}

async function toggleFormatIncludeWhenRenaming(cf: CustomFormat) {
  togglingFormatId.value = cf.id
  try {
    const next = !cf.include_when_renaming
    await apiFetch(`/api/v1/quality/formats/${cf.id}`, {
      method: 'PUT',
      body: JSON.stringify({
        name: cf.name,
        description: cf.description,
        include_when_renaming: next,
        conditions: cf.conditions,
      }),
    })
    emit(
      'notify',
      next
        ? t('qualityProfiles.enabledRenameTag', { name: cf.name })
        : t('qualityProfiles.disabledRenameTag', { name: cf.name }),
    )
    emit('reload')
  } catch (err) {
    emit('error', formatApiError(err, 'qualityProfiles.updateFormatFailed'))
  } finally {
    togglingFormatId.value = null
  }
}

function sourceBadgeLabel(src: string): string {
  if (src === 'trash') return 'TRaSH'
  if (src === 'profilarr') return 'Profilarr'
  if (src === 'builtin') return t('qualitySaved.sourceBuiltin')
  if (src === 'simple') return t('qualitySaved.sourceBuiltin')
  return t('qualitySaved.sourceCustom')
}
</script>

<template>
  <div class="space-y-5">
    <!-- Top Profile Selector Bar -->
    <div class="space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex flex-wrap items-center gap-2 min-w-0">
          <span class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
            {{ mode === 'simple' ? t('qualityProfiles.simpleProfilesHeading') : t('qualityProfiles.advancedProfilesHeading') }} ({{ modeProfiles.length }})
          </span>
          <select
            v-if="modeProfiles.length > 1 && !profilesExpanded"
            :value="selectedId"
            :aria-label="t('qualityProfiles.selectProfileAria')"
            class="flex h-10 sm:h-8 w-full sm:w-auto sm:min-w-[200px] sm:max-w-[300px] rounded-md border border-input bg-background px-2.5 py-1 text-base sm:text-xs font-medium"
            @change="selectProfileById(($event.target as HTMLSelectElement).value)"
          >
            <option v-for="p in modeProfiles" :key="p.id" :value="p.id">
              {{ p.name }} ({{ formatMediaType(p.media_type) }})
            </option>
          </select>
          <Button
            v-if="modeProfiles.length > 1"
            type="button"
            size="sm"
            variant="outline"
            class="h-10 sm:h-8 text-xs"
            @click="profilesExpanded = !profilesExpanded"
          >
            <ChevronDown v-if="profilesExpanded" class="mr-1 size-3.5" />
            <ChevronRight v-else class="mr-1 size-3.5" />
            {{ profilesExpanded ? t('qualityProfiles.collapseList') : t('qualityProfiles.browseAll', { count: modeProfiles.length }) }}
          </Button>
          <div v-if="profilesExpanded && modeProfiles.length > 6" class="relative w-full sm:w-48">
            <Search class="pointer-events-none absolute left-2.5 top-3 sm:top-2 h-3.5 w-3.5 text-muted-foreground" />
            <Input
              v-model="profileSearch"
              :placeholder="t('qualityProfiles.filterProfilesPlaceholder')"
              class="h-10 sm:h-8 pl-8 text-base sm:text-xs w-full"
            />
          </div>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <label
            v-if="mode === 'advanced'"
            class="flex items-center gap-2 text-xs px-2.5 py-1.5 rounded-md border border-border bg-card cursor-pointer select-none"
          >
            <input v-model="showRawScores" type="checkbox" class="accent-primary" />
            <span>{{ t('qualityProfiles.showRawScores') }}</span>
          </label>
          <Button v-if="mode === 'advanced'" size="sm" variant="outline" @click="emit('openCatalog')">
            <Sparkles class="mr-1.5 h-3.5 w-3.5" />
            {{ t('qualityProfiles.syncFromCommunity') }}
          </Button>
          <Button size="sm" @click="showNewProfile = !showNewProfile">
            <Plus class="mr-1.5 h-3.5 w-3.5" />
            {{ mode === 'simple' ? t('qualityProfiles.newSimpleProfile') : t('qualityProfiles.newAdvancedProfile') }}
          </Button>
        </div>
      </div>

      <!-- Inline New Profile Card -->
      <Card v-if="showNewProfile" class="border-primary/40">
        <CardContent class="p-4 sm:p-5 space-y-3">
          <div v-if="mode === 'simple'" class="space-y-1.5">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              {{ t('qualityProfiles.quickFillTemplate') }}
            </div>
            <div class="flex flex-wrap gap-1.5">
              <button
                v-for="tpl in ([
                  { name: '1080p Movies', media: 'movies', preset: 'movie_1080p' },
                  { name: '4K Movies', media: 'movies', preset: 'movie_4k_only' },
                  { name: 'Watch ASAP (Movies)', media: 'movies', preset: 'movie_asap' },
                  { name: '4K Living Room', media: 'movies', preset: 'movie_4k_living' },
                  { name: 'TV Air-Night', media: 'tv', preset: 'tv_airnight' },
                  { name: '4K Prestige TV', media: 'tv', preset: 'tv_4k_prestige' },
                ] as const)"
                :key="tpl.name"
                type="button"
                class="min-h-10 sm:min-h-8 cursor-pointer rounded-md border border-border bg-muted/30 px-2.5 py-1 text-xs font-medium hover:border-primary/60 hover:bg-primary/10 transition-colors"
                @click="newProfileName = tpl.name; newProfileMediaType = tpl.media; newProfilePreset = tpl.preset"
              >
                {{ tpl.name }}
              </button>
            </div>
          </div>
          <div class="grid gap-3 sm:grid-cols-3 items-end">
            <div class="space-y-1">
              <Label class="text-xs">{{ t('qualityProfiles.profileName') }}</Label>
              <Input
                v-model="newProfileName"
                :placeholder="t('qualityProfiles.profileNamePlaceholder')"
                class="h-10 sm:h-9 text-base sm:text-sm"
                @keyup.enter="createNewProfile"
              />
            </div>
            <div class="space-y-1">
              <Label class="text-xs">{{ t('qualityProfiles.mediaType') }}</Label>
              <select
                v-model="newProfileMediaType"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option value="movies">{{ t('common.movies') }}</option>
                <option value="tv">{{ t('common.tvShows') }}</option>
                <option value="anime">{{ t('common.anime') }}</option>
                <option value="any">{{ t('qualitySaved.mediaMoviesAndTv') }}</option>
              </select>
            </div>
            <div class="space-y-1">
              <Label class="text-xs">{{ t('qualityProfiles.startingPreset') }}</Label>
              <select
                v-model="newProfilePreset"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option v-for="pr in newProfilePresets" :key="pr.id" :value="pr.id">
                  {{ pr.label }} ({{ pr.desc }})
                </option>
              </select>
            </div>
          </div>
          <div class="flex flex-wrap items-center justify-between gap-2 pt-1 border-t border-border/60">
            <p class="text-xs text-muted-foreground">
              {{ t('qualityProfiles.tipPrefix') }} <strong>1080p Movies</strong> {{ t('qualityProfiles.tipAnd') }} <strong>4K Movies</strong> {{ t('qualityProfiles.tipMiddle') }} <strong>{{ t('qualityProfiles.tipBothVersions') }}</strong> {{ t('qualityProfiles.tipSuffix') }}
            </p>
            <div class="flex items-center gap-2 shrink-0">
              <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="showNewProfile = false">
                {{ t('common.cancel') }}
              </Button>
              <Button size="sm" class="h-10 sm:h-8" :disabled="saving || !newProfileName.trim()" @click="createNewProfile">
                {{ t('qualityProfiles.createProfile') }}
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>

      <!-- Empty State for Simple Tab -->
      <Card v-if="!modeProfiles.length && mode === 'simple'" class="border-dashed">
        <CardContent class="p-4 sm:p-6 space-y-4">
          <div class="space-y-1">
            <h3 class="text-sm font-semibold">{{ t('qualityProfiles.emptySimpleTitle') }}</h3>
            <p class="text-xs text-muted-foreground">
              {{ t('qualityProfiles.emptySimpleDescPrefix') }} <strong>{{ t('qualityProfiles.newSimpleProfile') }}</strong> {{ t('qualityProfiles.emptySimpleDescSuffix') }}
            </p>
          </div>
          <div class="grid gap-2.5 sm:grid-cols-2 lg:grid-cols-4">
            <button
              type="button"
              class="text-left rounded-xl border border-border bg-card p-3 hover:border-primary/60 hover:bg-primary/5 transition-colors cursor-pointer"
              :disabled="saving"
              @click="quickCreateStarter('1080p Movies', 'movies', 'movie_1080p')"
            >
              <div class="text-xs font-semibold">1080p Movies</div>
              <div class="text-[11px] text-muted-foreground mt-0.5">1080p WEB-DL → 1080p Blu-ray</div>
            </button>
            <button
              type="button"
              class="text-left rounded-xl border border-border bg-card p-3 hover:border-primary/60 hover:bg-primary/5 transition-colors cursor-pointer"
              :disabled="saving"
              @click="quickCreateStarter('4K Movies', 'movies', 'movie_4k_only')"
            >
              <div class="text-xs font-semibold">4K Movies</div>
              <div class="text-[11px] text-muted-foreground mt-0.5">4K WEB-DL → 4K Blu-ray</div>
            </button>
            <button
              type="button"
              class="text-left rounded-xl border border-border bg-card p-3 hover:border-primary/60 hover:bg-primary/5 transition-colors cursor-pointer"
              :disabled="saving"
              @click="quickCreateStarter('Watch ASAP (Movies)', 'movies', 'movie_asap')"
            >
              <div class="text-xs font-semibold">Watch ASAP (Movies)</div>
              <div class="text-[11px] text-muted-foreground mt-0.5">CAM / TS → 1080p WEB-DL</div>
            </button>
            <button
              type="button"
              class="text-left rounded-xl border border-border bg-card p-3 hover:border-primary/60 hover:bg-primary/5 transition-colors cursor-pointer"
              :disabled="saving"
              @click="quickCreateStarter('TV Air-Night', 'tv', 'tv_airnight')"
            >
              <div class="text-xs font-semibold">TV Air-Night</div>
              <div class="text-[11px] text-muted-foreground mt-0.5">720p WEB / HDTV → 1080p WEB-DL</div>
            </button>
          </div>
        </CardContent>
      </Card>

      <!-- Empty State for TRaSH / Profilarr Tab -->
      <Card v-else-if="!modeProfiles.length && mode === 'advanced'" class="border-dashed">
        <CardContent class="p-4 sm:p-6 flex flex-col sm:flex-row sm:items-center sm:justify-between gap-4">
          <div class="space-y-1">
            <h3 class="text-sm font-semibold">{{ t('qualityProfiles.emptyAdvancedTitle') }}</h3>
            <p class="text-xs text-muted-foreground">
              {{ t('qualityProfiles.emptyAdvancedDesc') }}
            </p>
          </div>
          <Button size="sm" class="shrink-0" @click="emit('openCatalog')">
            <Sparkles class="mr-1.5 h-3.5 w-3.5" />
            {{ t('qualityProfiles.goToSync') }}
          </Button>
        </CardContent>
      </Card>

      <!-- Collapsible Profile Cards Grid -->
      <div v-else-if="profilesExpanded" class="grid gap-2.5 sm:grid-cols-2 lg:grid-cols-4">
        <button
          v-for="p in filteredProfiles"
          :key="p.id"
          type="button"
          class="text-left rounded-xl border p-3 transition-colors cursor-pointer"
          :class="
            selectedId === p.id
              ? 'border-primary bg-primary/5 ring-1 ring-primary'
              : 'border-border bg-card hover:border-muted-foreground/50'
          "
          @click="selectProfile(p)"
        >
          <div class="flex items-center justify-between gap-2">
            <span class="text-sm font-semibold truncate">{{ p.name }}</span>
            <div class="flex items-center gap-1 shrink-0">
              <Badge
                v-if="p.simple_config?.enabled"
                variant="outline"
                class="text-[10px] border-emerald-500/40 text-emerald-700 dark:text-emerald-400"
              >
                {{ t('qualitySaved.modeSimple') }}
              </Badge>
              <Badge
                :variant="p.source === 'trash' || p.source === 'profilarr' ? 'default' : 'secondary'"
                class="text-[10px]"
              >
                {{ sourceBadgeLabel(p.source) }}
              </Badge>
            </div>
          </div>
          <div class="mt-1 flex items-center justify-between gap-2 text-xs text-muted-foreground">
            <span class="truncate">{{ profileCardTargetLabel(p) }}</span>
            <span class="shrink-0">{{ formatMediaType(p.media_type) }}</span>
          </div>
        </button>
      </div>
    </div>

    <!-- Active Profile Unified Workspace -->
    <template v-if="draft">
      <!-- Plain-English Outcome Banner -->
      <Card>
        <CardHeader class="p-4 pb-3 sm:p-6 sm:pb-3">
          <div class="flex items-start justify-between gap-3">
            <div class="min-w-0 flex-1 space-y-1">
              <div class="flex flex-wrap items-center gap-2">
                <CardTitle class="text-lg break-words">{{ draft.name }}</CardTitle>
                <Badge variant="outline" class="text-xs">{{ formatMediaType(draft.media_type) }}</Badge>
                <Badge variant="secondary" class="text-xs">{{ sourceBadgeLabel(draft.source) }}</Badge>
              </div>
              <CardDescription class="text-sm">
                {{ simulation?.summary.narrative ?? t('qualityProfiles.evaluatingProfile') }}
              </CardDescription>
            </div>
            <div class="flex shrink-0 items-center gap-1.5">
              <Button
                v-if="dirty"
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="saving"
                @click="discardChanges"
              >
                {{ t('qualityProfiles.discard') }}
              </Button>
              <Button v-if="dirty" size="sm" class="h-10 sm:h-8" :disabled="saving" @click="saveProfile">
                <Save class="mr-1.5 h-3.5 w-3.5" />
                {{ t('common.saveChanges') }}
              </Button>
              <Button
                size="icon"
                variant="ghost"
                class="size-10 sm:size-8 text-destructive hover:text-destructive"
                :aria-label="t('qualityProfiles.deleteProfileAria', { name: draft.name })"
                :title="t('qualityProfiles.deleteProfileTitle')"
                :disabled="saving"
                @click="deleteActiveProfile"
              >
                <Trash2 class="h-4 w-4" />
              </Button>
            </div>
          </div>
        </CardHeader>
        <CardContent v-if="simulation" class="p-4 pt-0 sm:p-6 sm:pt-0">
          <div class="grid gap-3 md:grid-cols-3 pt-3 border-t border-border">
            <div class="rounded-lg border border-border bg-muted/20 p-3 space-y-2">
              <div class="text-xs font-semibold text-emerald-700 dark:text-emerald-400">{{ t('qualityProfiles.willDownload') }}</div>
              <div class="flex flex-wrap gap-1.5">
                <Badge
                  v-for="q in simulation.summary.will_download"
                  :key="q"
                  variant="outline"
                  class="text-[11px] border-emerald-500/40 text-emerald-700 dark:text-emerald-400"
                >
                  {{ q }}
                </Badge>
                <span v-if="!simulation.summary.will_download.length" class="text-xs text-muted-foreground">
                  {{ t('qualityProfiles.nothingAllowed') }}
                </span>
              </div>
            </div>

            <div class="rounded-lg border border-border bg-muted/20 p-3 space-y-2">
              <div class="text-xs font-semibold text-destructive">{{ t('qualityProfiles.alwaysBlocked') }}</div>
              <div class="flex flex-wrap gap-1.5">
                <Badge
                  v-for="b in simulation.summary.will_block"
                  :key="b"
                  variant="outline"
                  class="text-[11px] border-destructive/40 text-destructive"
                >
                  {{ b }}
                </Badge>
              </div>
            </div>

            <div class="rounded-lg border border-border bg-muted/20 p-3 space-y-1.5">
              <div class="text-xs font-semibold text-primary">{{ t('qualityProfiles.upgradeStory') }}</div>
              <p class="text-xs text-muted-foreground leading-relaxed">
                {{ simulation.summary.upgrade_story }}
              </p>
            </div>
          </div>
        </CardContent>
      </Card>

      <!-- Two-Column Workspace: Left = Simple Lifecycle OR Advanced Step 1+2, Right = Live Release Simulator -->
      <div class="grid gap-5 lg:grid-cols-12 items-start">
        <div class="min-w-0 lg:col-span-7 space-y-5">
          <!-- ==================== SIMPLE LIFECYCLE MODE ==================== -->
          <template v-if="isSimpleMode && draft.simple_config">
            <!-- Card 1: Movie / TV Lifecycle Timeline -->
            <Card class="overflow-hidden">
              <CardHeader class="p-4 pb-3 sm:p-6 sm:pb-3">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="flex items-center gap-2">
                    <Badge variant="secondary">{{ t('qualityProfiles.step1') }}</Badge>
                    <CardTitle class="text-sm">
                      {{ isTvProfile ? t('qualityProfiles.tvLifecycleTitle') : t('qualityProfiles.movieLifecycleTitle') }}
                    </CardTitle>
                  </div>
                  <label class="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer">
                    <input
                      v-model="draft.upgrade_allowed"
                      type="checkbox"
                      class="accent-primary"
                      @change="dirty = true; scheduleSimulation()"
                    />
                    {{ t('qualityProfiles.autoUpgradeOverTime') }}
                  </label>
                </div>
                <CardDescription class="text-xs">
                  {{ t('qualityProfiles.lifecycleDescPrefix') }} <strong>{{ t('qualityProfiles.lifecycleDescStart') }}</strong> {{ t('qualityProfiles.lifecycleDescAnd') }} <strong>{{ t('qualityProfiles.lifecycleDescStop') }}</strong>.
                </CardDescription>
              </CardHeader>
              <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0 space-y-4">
                <!-- 1-Click Presets -->
                <div class="grid grid-cols-2 gap-1.5 sm:grid-cols-3 lg:grid-cols-5">
                  <button
                    v-for="preset in activePresets"
                    :key="preset.id"
                    type="button"
                    class="min-h-9 sm:min-h-8 cursor-pointer rounded-lg border border-border bg-muted/20 px-2.5 py-1 text-left transition-colors hover:border-primary/60 hover:bg-primary/5"
                    @click="applySimplePreset(preset)"
                  >
                    <div class="text-xs font-semibold">{{ preset.label }}</div>
                    <div class="text-[10px] text-muted-foreground">{{ preset.desc }}</div>
                  </button>
                </div>

                <!-- Visual Stage Timeline -->
                <div class="grid grid-cols-2 gap-2 sm:grid-cols-4">
                  <button
                    v-for="stage in activeStages"
                    :key="stage.id"
                    type="button"
                    class="min-h-14 cursor-pointer rounded-lg border p-2 text-left transition-colors"
                    :class="
                      stageState(stage.id) === 'target' || stageState(stage.id) === 'single'
                        ? 'border-emerald-500/60 bg-emerald-500/10'
                        : stageState(stage.id) === 'start'
                          ? 'border-primary bg-primary/10'
                          : stageState(stage.id) === 'upgrade'
                            ? 'border-primary/40 bg-primary/5'
                            : 'border-dashed border-border/70 opacity-55 hover:opacity-85'
                    "
                    :title="stage.hint"
                    @click="onStagePillClick(stage.id)"
                  >
                    <div class="flex items-center justify-between gap-1">
                      <span class="text-xs font-semibold truncate">{{ stage.shortLabel }}</span>
                      <span
                        class="text-[10px] font-medium shrink-0"
                        :class="
                          stageState(stage.id) === 'target' || stageState(stage.id) === 'single'
                            ? 'text-emerald-700 dark:text-emerald-400'
                            : stageState(stage.id) === 'start'
                              ? 'text-primary'
                              : stageState(stage.id) === 'upgrade'
                                ? 'text-primary/80'
                                : 'text-muted-foreground'
                        "
                      >
                        {{
                          stageState(stage.id) === 'single'
                            ? t('qualityProfiles.stageSingle')
                            : stageState(stage.id) === 'target'
                              ? t('qualityProfiles.stageTarget')
                              : stageState(stage.id) === 'start'
                                ? t('qualityProfiles.stageStart')
                                : stageState(stage.id) === 'upgrade'
                                  ? t('qualityProfiles.stageUpgrade')
                                  : t('qualityProfiles.stageSkip')
                        }}
                      </span>
                    </div>
                    <div class="mt-0.5 text-[10px] text-muted-foreground truncate">
                      {{ stage.hint }}
                    </div>
                  </button>
                </div>

                <!-- Start & Finish Line Dropdowns -->
                <div class="grid gap-3 sm:grid-cols-2 pt-1">
                  <div class="space-y-1">
                    <Label class="text-xs font-medium">{{ t('qualityProfiles.startGrabbingLabel') }}</Label>
                    <select
                      :value="currentStartStageId"
                      class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                      @change="onStartStageChange(($event.target as HTMLSelectElement).value)"
                    >
                      <option v-for="stage in activeStages" :key="stage.id" :value="stage.id">
                        {{ stage.label }}
                      </option>
                    </select>
                  </div>
                  <div class="space-y-1">
                    <Label class="text-xs font-medium">{{ t('qualityProfiles.upgradeUpToLabel') }}</Label>
                    <select
                      :value="currentTargetStageId"
                      class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                      @change="onTargetStageChange(($event.target as HTMLSelectElement).value)"
                    >
                      <option v-for="stage in activeStages" :key="stage.id" :value="stage.id">
                        {{ stage.label }}
                      </option>
                    </select>
                  </div>
                </div>
              </CardContent>
            </Card>

            <!-- Card 2: Video Format, Language & Compatibility -->
            <Card class="overflow-hidden">
              <CardHeader class="p-4 pb-3 sm:p-6 sm:pb-3">
                <div class="flex items-center gap-2">
                  <Badge variant="secondary">{{ t('qualityProfiles.step2') }}</Badge>
                  <CardTitle class="text-sm">{{ t('qualityProfiles.videoFormatTitle') }}</CardTitle>
                </div>
                <CardDescription class="text-xs">
                  {{ t('qualityProfiles.videoFormatDesc') }}
                </CardDescription>
              </CardHeader>
              <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0 space-y-4">
                <div class="grid gap-3 sm:grid-cols-2">
                  <div class="min-w-0 space-y-1">
                    <Label class="text-xs font-medium">{{ t('qualityProfiles.videoEncoding') }}</Label>
                    <select
                      v-model="draft.simple_config.codec"
                      class="flex h-10 sm:h-9 w-full min-w-0 max-w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                      @change="dirty = true; scheduleSimulation()"
                    >
                      <option value="any">{{ t('qualityProfiles.codecAny') }}</option>
                      <option value="h264">{{ t('qualityProfiles.codecH264') }}</option>
                      <option value="h265">{{ t('qualityProfiles.codecH265') }}</option>
                      <option value="h264_only">{{ t('qualityProfiles.codecH264Only') }}</option>
                    </select>
                  </div>
                  <div class="min-w-0 space-y-1">
                    <Label class="text-xs font-medium">{{ t('qualityProfiles.audioLanguage') }}</Label>
                    <select
                      v-model="draft.simple_config.language"
                      class="flex h-10 sm:h-9 w-full min-w-0 max-w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                      @change="dirty = true; scheduleSimulation()"
                    >
                      <option value="english_prefer">{{ t('qualityProfiles.langEnglishPrefer') }}</option>
                      <option value="english_only">{{ t('qualityProfiles.langEnglishOnly') }}</option>
                      <option value="original">{{ t('qualityProfiles.langOriginal') }}</option>
                      <option value="any">{{ t('qualityProfiles.langAny') }}</option>
                    </select>
                  </div>
                </div>

                <div class="grid gap-2.5 sm:grid-cols-2">
                  <label class="flex items-start gap-2.5 rounded-lg border border-border bg-muted/15 p-3 cursor-pointer">
                    <input
                      v-model="draft.simple_config.prefer_hdr"
                      type="checkbox"
                      class="mt-0.5 accent-primary"
                      @change="dirty = true; scheduleSimulation()"
                    />
                    <div class="min-w-0">
                      <div class="text-xs font-semibold">{{ t('qualityProfiles.preferHdr') }}</div>
                      <div class="text-[11px] text-muted-foreground">{{ t('qualityProfiles.preferHdrDesc') }}</div>
                    </div>
                  </label>

                  <label class="flex items-start gap-2.5 rounded-lg border border-border bg-muted/15 p-3 cursor-pointer">
                    <input
                      v-model="draft.simple_config.avoid_incompatible"
                      type="checkbox"
                      class="mt-0.5 accent-primary"
                      @change="dirty = true; scheduleSimulation()"
                    />
                    <div class="min-w-0">
                      <div class="text-xs font-semibold">{{ t('qualityProfiles.avoidIncompatible') }}</div>
                      <div class="text-[11px] text-muted-foreground">{{ t('qualityProfiles.avoidIncompatibleDesc') }}</div>
                    </div>
                  </label>

                  <label class="flex items-start gap-2.5 rounded-lg border border-border bg-muted/15 p-3 cursor-pointer">
                    <input
                      v-model="draft.simple_config.prefer_surround"
                      type="checkbox"
                      class="mt-0.5 accent-primary"
                      @change="dirty = true; scheduleSimulation()"
                    />
                    <div class="min-w-0">
                      <div class="text-xs font-semibold">{{ t('qualityProfiles.preferSurround') }}</div>
                      <div class="text-[11px] text-muted-foreground">{{ t('qualityProfiles.preferSurroundDesc') }}</div>
                    </div>
                  </label>

                  <label class="flex items-start gap-2.5 rounded-lg border border-border bg-muted/15 p-3 cursor-pointer">
                    <input
                      v-model="draft.simple_config.block_junk"
                      type="checkbox"
                      class="mt-0.5 accent-primary"
                      @change="dirty = true; scheduleSimulation()"
                    />
                    <div class="min-w-0">
                      <div class="text-xs font-semibold">{{ t('qualityProfiles.blockJunk') }}</div>
                      <div class="text-[11px] text-muted-foreground">{{ t('qualityProfiles.blockJunkDesc') }}</div>
                    </div>
                  </label>
                </div>
              </CardContent>
            </Card>

            <!-- Card 3: Release Groups & Auto-Updating Community Blocklist -->
            <Card class="overflow-hidden">
              <CardHeader class="p-4 pb-3 sm:p-6 sm:pb-3">
                <div class="flex items-center gap-2">
                  <Badge variant="secondary">{{ t('qualityProfiles.step3') }}</Badge>
                  <CardTitle class="text-sm">{{ t('qualityProfiles.releaseGroupsTitle') }}</CardTitle>
                </div>
                <CardDescription class="text-xs">
                  {{ t('qualityProfiles.releaseGroupsDesc') }}
                </CardDescription>
              </CardHeader>
              <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0 space-y-4">
                <!-- Community Blocklist Source Selector -->
                <div class="rounded-lg border border-border bg-muted/20 p-3 space-y-3">
                  <label class="flex items-start gap-2.5 cursor-pointer">
                    <input
                      v-model="draft.simple_config.block_known_bad_groups"
                      type="checkbox"
                      class="mt-0.5 accent-primary"
                      @change="dirty = true; scheduleSimulation()"
                    />
                    <div class="min-w-0 flex-1">
                      <div class="flex flex-wrap items-center gap-2">
                        <span class="text-xs font-semibold">{{ t('qualityProfiles.autoBlockBadGroups') }}</span>
                        <Badge variant="outline" class="text-[10px]">
                          <ShieldAlert class="mr-1 size-3" />
                          {{ t('qualityProfiles.groupsActive', { count: badGroupsFeed.groups.length }) }}
                        </Badge>
                      </div>
                      <p class="text-[11px] text-muted-foreground mt-0.5">
                        {{ t('qualityProfiles.autoBlockBadGroupsHint') }}
                      </p>
                    </div>
                  </label>

                  <div class="flex flex-col gap-2 sm:flex-row sm:items-center">
                    <select
                      v-model="badGroupsSource"
                      class="flex h-10 sm:h-8 w-full min-w-0 max-w-full sm:flex-1 rounded-md border border-input bg-background px-3 py-1 text-base sm:text-xs"
                      :disabled="refreshingBadGroups"
                      @change="onBadGroupsSourceChange"
                    >
                      <option value="trash">{{ t('qualityProfiles.badGroupsSourceTrash') }}</option>
                      <option value="dictionarry">{{ t('qualityProfiles.badGroupsSourceDictionarry') }}</option>
                      <option value="both">{{ t('qualityProfiles.badGroupsSourceBoth') }}</option>
                      <option value="custom">{{ t('qualityProfiles.badGroupsSourceCustom') }}</option>
                    </select>
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      class="h-10 sm:h-8 shrink-0 text-xs"
                      :disabled="refreshingBadGroups"
                      @click="refreshBadGroupsNow"
                    >
                      <RefreshCw class="mr-1.5 size-3.5" :class="{ 'animate-spin': refreshingBadGroups }" />
                      {{ t('qualityProfiles.refreshNow') }}
                    </Button>
                  </div>

                  <div v-if="badGroupsSource === 'custom'" class="flex flex-col gap-2 sm:flex-row">
                    <Input
                      v-model="badGroupsCustomUrl"
                      placeholder="https://raw.githubusercontent.com/.../groups.txt"
                      class="h-10 sm:h-8 flex-1 text-base sm:text-xs font-mono"
                    />
                    <Button
                      type="button"
                      size="sm"
                      class="h-10 sm:h-8 shrink-0 text-xs"
                      :disabled="refreshingBadGroups || !badGroupsCustomUrl.trim()"
                      @click="saveAndRefreshBadGroups"
                    >
                      {{ t('qualityProfiles.saveAndSync') }}
                    </Button>
                  </div>

                  <div class="flex flex-wrap items-center justify-between gap-2 text-[11px] text-muted-foreground">
                    <span>
                      {{
                        badGroupsFeed.last_synced_at
                          ? t('qualityProfiles.lastSynced', { time: formatDateTime(badGroupsFeed.last_synced_at, undefined, locale) })
                          : t('qualityProfiles.usingBuiltinSeed')
                      }}
                    </span>
                    <span v-if="badGroupsFeed.last_error" class="text-destructive">
                      {{ badGroupsFeed.last_error }}
                    </span>
                  </div>
                </div>

                <!-- Custom Avoid & Prefer Group Chips -->
                <div class="grid gap-4 sm:grid-cols-2">
                  <div class="min-w-0 space-y-2">
                    <Label class="text-xs font-medium">{{ t('qualityProfiles.extraAvoidGroups') }}</Label>
                    <div class="flex gap-1.5">
                      <Input
                        v-model="avoidGroupInput"
                        :placeholder="t('qualityProfiles.avoidGroupsPlaceholder')"
                        class="h-10 sm:h-8 min-w-0 flex-1 text-base sm:text-xs"
                        @keyup.enter="addGroupChip('avoid_groups')"
                      />
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        class="h-10 sm:h-8 shrink-0 text-xs"
                        @click="addGroupChip('avoid_groups')"
                      >
                        {{ t('qualityProfiles.add') }}
                      </Button>
                    </div>
                    <div class="flex flex-wrap gap-1.5">
                      <Badge
                        v-for="grp in draft.simple_config.avoid_groups"
                        :key="grp"
                        variant="outline"
                        class="gap-1 border-destructive/40 text-destructive text-[11px]"
                      >
                        <span>{{ grp }}</span>
                        <button
                          type="button"
                          class="cursor-pointer hover:opacity-75"
                          :aria-label="t('qualityProfiles.removeGroupAria', { group: grp })"
                          @click="removeGroupChip('avoid_groups', grp)"
                        >
                          <X class="size-3" />
                        </button>
                      </Badge>
                      <span v-if="!draft.simple_config.avoid_groups.length" class="text-[11px] text-muted-foreground">
                        {{ t('qualityProfiles.noneAdded') }}
                      </span>
                    </div>
                  </div>

                  <div class="min-w-0 space-y-2">
                    <Label class="text-xs font-medium">{{ t('qualityProfiles.favoritePreferGroups') }}</Label>
                    <div class="flex gap-1.5">
                      <Input
                        v-model="preferGroupInput"
                        :placeholder="t('qualityProfiles.preferGroupsPlaceholder')"
                        class="h-10 sm:h-8 min-w-0 flex-1 text-base sm:text-xs"
                        @keyup.enter="addGroupChip('prefer_groups')"
                      />
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        class="h-10 sm:h-8 shrink-0 text-xs"
                        @click="addGroupChip('prefer_groups')"
                      >
                        {{ t('qualityProfiles.add') }}
                      </Button>
                    </div>
                    <div class="flex flex-wrap gap-1.5">
                      <Badge
                        v-for="grp in draft.simple_config.prefer_groups"
                        :key="grp"
                        variant="outline"
                        class="gap-1 border-emerald-500/40 text-emerald-700 dark:text-emerald-400 text-[11px]"
                      >
                        <span>{{ grp }}</span>
                        <button
                          type="button"
                          class="cursor-pointer hover:opacity-75"
                          :aria-label="t('qualityProfiles.removeGroupAria', { group: grp })"
                          @click="removeGroupChip('prefer_groups', grp)"
                        >
                          <X class="size-3" />
                        </button>
                      </Badge>
                      <span v-if="!draft.simple_config.prefer_groups.length" class="text-[11px] text-muted-foreground">
                        {{ t('qualityProfiles.overridesBlocklistHint') }}
                      </span>
                    </div>
                  </div>
                </div>
              </CardContent>
            </Card>
          </template>

          <!-- ==================== ADVANCED TRaSH / PROFILARR MODE ==================== -->
          <template v-else>
          <!-- Step 1: Allowed Qualities & Upgrade Target -->
          <Card class="overflow-hidden">
            <CardHeader class="pb-3">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <Badge variant="secondary">{{ t('qualityProfiles.step1') }}</Badge>
                  <CardTitle class="text-sm">{{ t('qualityProfiles.allowedQualitiesTitle') }}</CardTitle>
                </div>
                <label class="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer">
                  <input
                    v-model="draft.upgrade_allowed"
                    type="checkbox"
                    class="accent-primary"
                    @change="dirty = true; scheduleSimulation()"
                  />
                  {{ t('qualityProfiles.allowAutomaticUpgrades') }}
                </label>
              </div>
              <CardDescription class="text-xs">
                {{ t('qualityProfiles.allowedQualitiesDescPrefix') }} <strong>{{ t('qualityProfiles.setTarget') }}</strong> {{ t('qualityProfiles.allowedQualitiesDescSuffix') }}
              </CardDescription>
            </CardHeader>
            <CardContent class="space-y-1.5">
              <div
                v-for="(tier, idx) in draft.qualities"
                :key="tier.name"
                class="rounded-lg border px-3 py-2 transition-colors space-y-2"
                :class="
                  tier.allowed
                    ? 'border-border bg-muted/20'
                    : 'border-dashed border-border/70 opacity-60'
                "
              >
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="flex flex-wrap items-center gap-2 min-w-0">
                    <input
                      type="checkbox"
                      :checked="tier.allowed"
                      class="accent-primary cursor-pointer"
                      @change="toggleTierAllowed(idx)"
                    />
                    <span class="text-xs font-medium">{{ qualityDisplayLabel(tier.name) }}</span>
                    <span v-if="showRawScores" class="text-[11px] font-mono text-muted-foreground">
                      {{ tier.name }}
                    </span>
                    <Badge
                      v-if="tier.allowed && tier.name === draft.cutoff_quality"
                      class="text-[10px]"
                    >
                      {{ t('qualityProfiles.upgradeTargetBadge') }}
                    </Badge>
                    <Badge
                      v-if="tier.group"
                      variant="outline"
                      class="text-[10px] border-sky-500/40 text-sky-700 dark:text-sky-300"
                    >
                      {{ t('qualityProfiles.groupBadge', { group: tier.group }) }}
                    </Badge>
                    <Badge
                      v-if="tierSizeHint(tier).isOverride"
                      variant="outline"
                      class="text-[10px] border-amber-500/40 text-amber-700 dark:text-amber-400"
                    >
                      {{ t('qualityProfiles.customLimitsBadge') }}
                    </Badge>
                  </div>
                  <div class="flex flex-wrap items-center gap-2 shrink-0">
                    <span class="text-[11px] text-muted-foreground">
                      {{ tierSizeHint(tier).label }}
                    </span>
                    <Button
                      v-if="tier.allowed"
                      size="sm"
                      variant="ghost"
                      class="h-6 px-2 text-[11px]"
                      @click="editingLimitsTier = editingLimitsTier === tier.name ? null : tier.name"
                    >
                      {{ editingLimitsTier === tier.name ? t('qualityProfiles.hide') : t('qualityProfiles.limitsAndGroup') }}
                    </Button>
                    <Button
                      v-if="tier.allowed && tier.name !== draft.cutoff_quality"
                      size="sm"
                      variant="outline"
                      class="h-6 px-2 text-[11px]"
                      @click="setCutoff(tier.name)"
                    >
                      {{ t('qualityProfiles.setTarget') }}
                    </Button>
                  </div>
                </div>

                <div
                  v-if="editingLimitsTier === tier.name"
                  class="grid grid-cols-1 gap-2 border-t border-border/60 pt-2 sm:grid-cols-2 lg:grid-cols-4"
                >
                  <div class="space-y-1">
                    <Label class="text-[11px] text-muted-foreground">{{ t('qualityProfiles.qualityGroupLabel') }}</Label>
                    <Input
                      type="text"
                      :model-value="tier.group ?? ''"
                      :placeholder="t('qualityProfiles.qualityGroupPlaceholder')"
                      class="h-9 sm:h-7 text-base sm:text-xs"
                      @update:model-value="updateTierGroup(idx, String($event ?? ''))"
                    />
                  </div>
                  <div class="space-y-1">
                    <Label class="text-[11px] text-muted-foreground">{{ t('qualityProfiles.minMbMinLabel') }}</Label>
                    <Input
                      type="number"
                      min="0"
                      step="1"
                      :model-value="tier.min_mb_per_min ?? ''"
                      :placeholder="t('qualityProfiles.globalDefaultPlaceholder')"
                      class="h-9 sm:h-7 text-base sm:text-xs font-mono"
                      @update:model-value="updateTierLimit(idx, 'min_mb_per_min', String($event ?? ''))"
                    />
                  </div>
                  <div class="space-y-1">
                    <Label class="text-[11px] text-muted-foreground">{{ t('qualityProfiles.maxMbMinLabel') }}</Label>
                    <Input
                      type="number"
                      min="0"
                      step="1"
                      :model-value="tier.max_mb_per_min ?? ''"
                      :placeholder="t('qualityProfiles.globalDefaultPlaceholder')"
                      class="h-9 sm:h-7 text-base sm:text-xs font-mono"
                      @update:model-value="updateTierLimit(idx, 'max_mb_per_min', String($event ?? ''))"
                    />
                  </div>
                  <div class="flex items-end">
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      class="h-9 sm:h-7 w-full text-xs"
                      :disabled="!tierSizeHint(tier).isOverride"
                      @click="resetTierLimits(idx)"
                    >
                      {{ t('qualityProfiles.resetToGlobal') }}
                    </Button>
                  </div>
                </div>
              </div>
            </CardContent>
          </Card>

          <!-- Step 2: Grouped Preferences & Filters (Custom Formats) -->
          <Card class="overflow-hidden">
            <CardHeader class="p-4 pb-3 sm:p-6 sm:pb-3">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <Badge variant="secondary">{{ t('qualityProfiles.step2') }}</Badge>
                  <CardTitle class="text-sm">{{ t('qualityProfiles.preferencesAndRulesTitle') }}</CardTitle>
                </div>
                <Button
                  v-if="showRawScores"
                  size="sm"
                  variant="outline"
                  class="h-10 sm:h-7 text-xs"
                  @click="showNewFormat = !showNewFormat"
                >
                  <Plus class="mr-1 h-3 w-3" />
                  {{ t('qualityProfiles.newRegexFormat') }}
                </Button>
              </div>
              <CardDescription class="text-xs">
                {{ t('qualityProfiles.preferencesDescPrefix') }} <strong>{{ t('common.all') }}</strong> {{ t('qualityProfiles.preferencesDescSuffix') }}
              </CardDescription>
            </CardHeader>
            <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
              <!-- Advanced Raw Thresholds -->
              <div
                v-if="showRawScores"
                class="grid gap-3 sm:grid-cols-3 rounded-lg border border-border bg-muted/20 p-3"
              >
                <div class="space-y-1">
                  <Label class="text-xs font-medium">{{ t('qualityProfiles.minScoreToGrab') }}</Label>
                  <Input
                    v-model.number="draft.min_format_score"
                    type="number"
                    class="h-10 sm:h-8 text-base sm:text-xs font-mono"
                    @input="dirty = true; scheduleSimulation()"
                  />
                  <p class="text-[11px] text-muted-foreground">{{ t('qualityProfiles.minScoreHint') }}</p>
                </div>
                <div class="space-y-1">
                  <Label class="text-xs font-medium">{{ t('qualityProfiles.upgradeUntilScore') }}</Label>
                  <Input
                    v-model.number="draft.cutoff_format_score"
                    type="number"
                    class="h-10 sm:h-8 text-base sm:text-xs font-mono"
                    @input="dirty = true; scheduleSimulation()"
                  />
                  <p class="text-[11px] text-muted-foreground">{{ t('qualityProfiles.upgradeUntilHint') }}</p>
                </div>
                <div class="space-y-1">
                  <Label class="text-xs font-medium">{{ t('qualityProfiles.minUpgradeGain') }}</Label>
                  <Input
                    v-model.number="draft.min_upgrade_increment"
                    type="number"
                    class="h-10 sm:h-8 text-base sm:text-xs font-mono"
                    @input="dirty = true; scheduleSimulation()"
                  />
                  <p class="text-[11px] text-muted-foreground">{{ t('qualityProfiles.minUpgradeGainHint') }}</p>
                </div>
              </div>

              <!-- Optional New Custom Format Creator (Advanced) -->
              <div
                v-if="showRawScores && showNewFormat"
                class="rounded-lg border border-primary/40 bg-muted/20 p-3 space-y-2.5"
              >
                <div class="text-xs font-semibold">{{ t('qualityProfiles.createCustomFormatTitle') }}</div>
                <div class="grid gap-2 sm:grid-cols-2">
                  <Input
                    v-model="newFormatName"
                    :placeholder="t('qualityProfiles.formatNamePlaceholder')"
                    class="h-10 sm:h-8 text-base sm:text-xs"
                  />
                  <select
                    v-model="newFormatType"
                    class="flex h-10 sm:h-8 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  >
                    <option value="release_title">{{ t('qualityProfiles.condReleaseTitle') }}</option>
                    <option value="release_group">{{ t('qualityProfiles.condReleaseGroup') }}</option>
                    <option value="hdr">{{ t('qualityProfiles.condHdr') }}</option>
                    <option value="audio_codec">{{ t('qualityProfiles.condAudioCodec') }}</option>
                    <option value="video_codec">{{ t('qualityProfiles.condVideoCodec') }}</option>
                    <option value="edition">{{ t('qualityProfiles.condEdition') }}</option>
                  </select>
                </div>
                <Input
                  v-model="newFormatPattern"
                  :placeholder="t('qualityProfiles.formatPatternPlaceholder')"
                  class="h-10 sm:h-8 text-base sm:text-xs font-mono"
                />
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="flex flex-wrap items-center gap-3">
                    <label class="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer">
                      <input v-model="newFormatNegate" type="checkbox" class="accent-primary" />
                      {{ t('qualityProfiles.negateCondition') }}
                    </label>
                    <label class="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer">
                      <input v-model="newFormatIncludeWhenRenaming" type="checkbox" class="accent-primary" />
                      {{ t('qualityProfiles.includeWhenRenaming') }}
                    </label>
                  </div>
                  <Button size="sm" class="h-10 sm:h-7 text-xs" :disabled="saving" @click="createCustomFormat">
                    {{ t('qualityProfiles.addFormat') }}
                  </Button>
                </div>
              </div>

              <!-- Search, Filter Pills & Expand/Collapse Controls -->
              <div class="space-y-2.5">
                <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
                  <div class="relative flex-1">
                    <Search class="pointer-events-none absolute left-2.5 top-3 sm:top-2 size-3.5 text-muted-foreground" />
                    <Input
                      v-model="formatSearch"
                      :placeholder="t('qualityProfiles.searchRulesPlaceholder')"
                      class="h-10 sm:h-8 pl-8 text-base sm:text-sm"
                    />
                  </div>
                  <Button
                    v-if="groupedFormats.length > 0 && !formatSearch.trim()"
                    type="button"
                    size="sm"
                    variant="outline"
                    class="h-10 sm:h-8 shrink-0 text-xs"
                    @click="toggleAllGroups"
                  >
                    {{ allGroupsExpanded ? t('qualityProfiles.collapseAll') : t('qualityProfiles.expandAll') }}
                  </Button>
                </div>

                <div class="scrollbar-none flex items-center gap-1.5 overflow-x-auto pb-0.5">
                  <button
                    v-for="pill in ([
                      { key: 'active', label: t('qualityProfiles.filterActive', { count: activeFormatCount }) },
                      { key: 'preferred', label: t('qualityProfiles.filterPreferred', { count: preferredFormatCount }) },
                      { key: 'blocked', label: t('qualityProfiles.filterBlocked', { count: blockedFormatCount }) },
                      { key: 'all', label: t('qualityProfiles.filterAll', { count: formats.length }) },
                    ] as const)"
                    :key="pill.key"
                    type="button"
                    class="min-h-10 sm:min-h-7 shrink-0 cursor-pointer rounded-md border px-2.5 py-1 text-xs font-medium transition-colors"
                    :class="
                      formatFilter === pill.key
                        ? 'border-primary bg-primary text-primary-foreground'
                        : 'border-border bg-background text-muted-foreground hover:text-foreground'
                    "
                    @click="formatFilter = pill.key"
                  >
                    {{ pill.label }}
                  </button>
                </div>
              </div>

              <!-- Empty filter state -->
              <div
                v-if="groupedFormats.length === 0"
                class="rounded-lg border border-dashed bg-muted/20 p-6 text-center text-xs text-muted-foreground"
              >
                <p v-if="formatSearch.trim()">{{ t('qualityProfiles.noRulesMatchQuery', { query: formatSearch }) }}</p>
                <p v-else>{{ t('qualityProfiles.noRulesInFilterPrefix') }} <strong>{{ t('common.all') }}</strong> {{ t('qualityProfiles.noRulesInFilterSuffix') }}</p>
              </div>

              <!-- Collapsible Grouped Custom Formats -->
              <div
                v-for="group in groupedFormats"
                :key="group.key"
                class="overflow-hidden rounded-lg border border-border"
              >
                <button
                  type="button"
                  class="flex min-h-11 sm:min-h-9 w-full cursor-pointer items-center justify-between gap-2 bg-muted/30 px-3 py-2 text-left transition-colors hover:bg-muted/50"
                  :aria-expanded="isGroupExpanded(group.key)"
                  @click="toggleGroup(group.key)"
                >
                  <div class="flex min-w-0 items-center gap-2">
                    <ChevronDown v-if="isGroupExpanded(group.key)" class="size-4 shrink-0 text-muted-foreground" />
                    <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
                    <span class="truncate text-xs font-semibold uppercase tracking-wider text-foreground">
                      {{ group.label }}
                    </span>
                    <Badge variant="secondary" class="font-mono text-[10px]">{{ group.items.length }}</Badge>
                  </div>
                  <div class="flex shrink-0 items-center gap-1.5 text-[11px]">
                    <span v-if="group.preferredCount > 0" class="text-emerald-700 dark:text-emerald-400 font-medium">
                      {{ t('qualityProfiles.preferredCount', { count: group.preferredCount }) }}
                    </span>
                    <span v-if="group.preferredCount > 0 && group.blockedCount > 0" class="text-muted-foreground">·</span>
                    <span v-if="group.blockedCount > 0" class="text-destructive font-medium">
                      {{ t('qualityProfiles.blockedCount', { count: group.blockedCount }) }}
                    </span>
                  </div>
                </button>

                <div v-if="isGroupExpanded(group.key)" class="divide-y divide-border/70 p-2 space-y-1.5">
                  <div
                    v-for="cf in group.items"
                    :key="cf.id"
                    class="rounded-md border border-border/70 bg-muted/10 p-2.5 flex flex-col sm:flex-row sm:items-center sm:justify-between gap-2"
                  >
                    <div class="min-w-0">
                      <div class="flex flex-wrap items-center gap-1.5">
                        <span class="text-xs font-medium break-words">{{ cf.name }}</span>
                        <Badge
                          v-if="cf.include_when_renaming"
                          variant="outline"
                          class="text-[10px] text-muted-foreground"
                        >
                          {{ t('qualityProfiles.renameBadge') }}
                        </Badge>
                      </div>
                      <div
                        v-if="cf.description && !showRawScores"
                        class="text-[11px] text-muted-foreground truncate"
                      >
                        {{ cf.description }}
                      </div>
                      <div v-if="showRawScores" class="flex flex-wrap items-center gap-3 text-[11px] font-mono text-muted-foreground mt-0.5">
                        <span>{{ t('qualityProfiles.conditionsCount', { source: cf.source, count: cf.conditions.length }, cf.conditions.length) }}</span>
                        <label class="inline-flex cursor-pointer items-center gap-1 font-sans">
                          <input
                            type="checkbox"
                            class="accent-primary"
                            :checked="cf.include_when_renaming"
                            :disabled="togglingFormatId === cf.id"
                            @change="toggleFormatIncludeWhenRenaming(cf)"
                          />
                          <span>{{ t('qualityProfiles.includeWhenRenaming') }}</span>
                        </label>
                      </div>
                    </div>
                    <div class="flex flex-wrap items-center gap-1 shrink-0">
                      <template v-if="showRawScores">
                        <Input
                          type="number"
                          :model-value="getFormatScore(cf.id)"
                          class="h-10 sm:h-7 w-24 text-base sm:text-xs font-mono"
                          @update:model-value="setFormatScore(cf.id, Number($event) || 0)"
                        />
                      </template>
                      <template v-else>
                        <button
                          v-for="st in STANCES"
                          :key="st.key"
                          type="button"
                          class="min-h-9 sm:min-h-7 text-[11px] px-2 py-1 rounded-md border transition-colors cursor-pointer"
                          :class="
                            scoreToStance(getFormatScore(cf.id)) === st.key
                              ? st.key === 'never'
                                ? 'border-destructive/50 bg-destructive/15 text-destructive font-semibold'
                                : st.key === 'avoid'
                                  ? 'border-amber-500/50 bg-amber-500/15 text-amber-700 dark:text-amber-400 font-semibold'
                                  : st.key === 'top'
                                    ? 'border-emerald-500/50 bg-emerald-500/15 text-emerald-700 dark:text-emerald-400 font-semibold'
                                    : st.key === 'prefer'
                                      ? 'border-primary/50 bg-primary/15 text-primary font-semibold'
                                      : 'border-border bg-muted text-foreground font-semibold'
                              : 'border-border text-muted-foreground hover:text-foreground'
                          "
                          @click="setFormatScore(cf.id, st.score)"
                        >
                          {{ st.label }}
                        </button>
                      </template>
                    </div>
                  </div>
                </div>
              </div>
            </CardContent>
          </Card>
          </template>
        </div>

        <!-- Right Column: Live Release Simulator -->
        <div class="min-w-0 lg:col-span-5 lg:sticky lg:top-4 space-y-4">
          <Card class="overflow-hidden">
            <CardHeader class="p-4 pb-3 sm:p-6 sm:pb-3">
              <div class="flex items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <Badge variant="secondary">{{ t('qualityProfiles.livePreviewBadge') }}</Badge>
                  <CardTitle class="text-sm">{{ t('qualityProfiles.livePreviewTitle') }}</CardTitle>
                </div>
                <span v-if="simulating" class="text-[11px] text-muted-foreground">{{ t('qualityProfiles.updating') }}</span>
              </div>
              <CardDescription class="text-xs">
                {{ t('qualityProfiles.livePreviewDesc') }}
              </CardDescription>
            </CardHeader>
            <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0 space-y-3">
              <!-- Optional Custom Release Input -->
              <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:gap-1.5">
                <Input
                  v-model="customReleaseTitle"
                  :placeholder="t('qualityProfiles.testReleasePlaceholder')"
                  class="h-10 sm:h-8 w-full sm:flex-1 min-w-0 text-base sm:text-xs font-mono"
                  @keyup.enter="runSimulation"
                />
                <div class="flex items-center gap-1.5 shrink-0">
                  <div class="relative flex-1 sm:flex-none">
                    <Input
                      v-model="customSizeGb"
                      type="number"
                      step="0.5"
                      class="h-10 sm:h-8 w-full sm:w-20 pr-7 text-base sm:text-xs font-mono"
                      :title="t('qualityProfiles.sizeGbTitle')"
                    />
                    <span class="pointer-events-none absolute right-2 top-3 sm:top-2 text-[10px] text-muted-foreground">
                      GB
                    </span>
                  </div>
                  <Button size="sm" variant="outline" class="h-10 sm:h-8 px-3 sm:px-2.5 shrink-0 text-xs" @click="runSimulation">
                    <FlaskConical class="mr-1 h-3.5 w-3.5" />
                    {{ t('qualityProfiles.test') }}
                  </Button>
                </div>
              </div>

              <!-- Best Pick Callout -->
              <div
                v-if="simulation?.best_pick"
                class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 p-3 space-y-1"
              >
                <div class="text-xs font-semibold text-emerald-700 dark:text-emerald-400 flex items-center gap-1.5">
                  <Check class="h-3.5 w-3.5" />
                  {{ t('qualityProfiles.wouldGrabFirst', { quality: simulation.best_pick.quality_label, size: simulation.best_pick.size_gb }) }}
                </div>
                <div class="text-[11px] font-mono text-muted-foreground truncate">
                  {{ simulation.best_pick.raw_title }}
                </div>
              </div>
              <div
                v-else-if="simulation"
                class="rounded-lg border border-destructive/40 bg-destructive/10 p-3 text-xs text-destructive"
              >
                {{ t('qualityProfiles.noSampleGrabbed') }}
              </div>

              <!-- Ranked Release List -->
              <div v-if="simulation" class="space-y-2 max-h-[620px] overflow-y-auto pr-1">
                <div
                  v-for="rel in simulation.releases"
                  :key="rel.raw_title"
                  class="rounded-lg border p-2.5 space-y-1.5"
                  :class="
                    rel.is_best_pick
                      ? 'border-emerald-500/50 bg-emerald-500/5'
                      : rel.accepted
                        ? 'border-border bg-muted/15'
                        : 'border-dashed border-border/70 opacity-75'
                  "
                >
                  <div class="flex items-start justify-between gap-2">
                    <div class="min-w-0">
                      <div class="flex flex-wrap items-center gap-1.5 text-xs">
                        <span class="font-semibold">{{ rel.quality_label }}</span>
                        <span class="text-muted-foreground">· {{ rel.size_gb }} GB</span>
                        <span v-if="showRawScores" class="font-mono text-muted-foreground">
                          · {{ t('qualityProfiles.scoreLabel', { score: `${rel.custom_format_score > 0 ? '+' : ''}${rel.custom_format_score}` }) }}
                        </span>
                      </div>
                      <div class="text-[11px] font-mono text-muted-foreground truncate" :title="rel.raw_title">
                        {{ rel.raw_title }}
                      </div>
                    </div>
                    <Badge
                      :variant="rel.is_best_pick ? 'default' : rel.accepted ? 'secondary' : 'destructive'"
                      class="text-[10px] shrink-0"
                    >
                      {{
                        rel.is_best_pick
                          ? t('qualityProfiles.bestPickBadge')
                          : rel.accepted
                            ? t('qualityProfiles.acceptedRankBadge', { rank: rel.rank })
                            : t('qualityProfiles.blockedBadge')
                      }}
                    </Badge>
                  </div>
                  <div class="text-[11px] pt-1 border-t border-border/60">
                    <span v-if="!rel.accepted" class="text-destructive">
                      {{ rel.rejection_reasons[0] }}
                    </span>
                    <span v-else-if="rel.matched_formats.length" class="text-muted-foreground">
                      {{ t('qualityProfiles.matchesLabel') }}
                      <span
                        v-for="(mf, i) in rel.matched_formats"
                        :key="mf.id"
                        :class="mf.score > 0 ? 'text-emerald-700 dark:text-emerald-400' : mf.score < 0 ? 'text-amber-700 dark:text-amber-400' : ''"
                      >
                        {{ mf.name }}<template v-if="showRawScores"> ({{ mf.score > 0 ? '+' : '' }}{{ mf.score }})</template><template v-if="i < rel.matched_formats.length - 1"> · </template>
                      </span>
                    </span>
                    <span v-else class="text-muted-foreground">{{ t('qualityProfiles.cleanBaselineRelease') }}</span>
                  </div>
                </div>
              </div>
            </CardContent>
          </Card>
        </div>
      </div>
      <!-- Sticky Bottom Explicit Save / Discard Bar (always visible while editing) -->
      <div
        v-if="dirty"
        role="region"
        :aria-label="t('qualityProfiles.unsavedRegionAria')"
        class="sticky bottom-3 z-30 flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between rounded-xl border border-primary/50 bg-card/95 backdrop-blur px-4 py-3 shadow-lg"
      >
        <div class="min-w-0">
          <div class="text-xs font-semibold">{{ t('qualityProfiles.unsavedTitle', { name: draft.name }) }}</div>
          <div class="text-[11px] text-muted-foreground">
            {{ t('qualityProfiles.unsavedHint') }}
          </div>
        </div>
        <div class="flex items-center gap-2 shrink-0">
          <Button
            type="button"
            size="sm"
            variant="outline"
            class="h-10 sm:h-8 flex-1 sm:flex-none"
            :disabled="saving"
            @click="discardChanges"
          >
            {{ t('qualityProfiles.discard') }}
          </Button>
          <Button
            type="button"
            size="sm"
            class="h-10 sm:h-8 flex-1 sm:flex-none"
            :disabled="saving"
            @click="saveProfile"
          >
            <Save class="mr-1.5 h-3.5 w-3.5" />
            {{ t('common.saveChanges') }}
          </Button>
        </div>
      </div>
    </template>
  </div>
</template>

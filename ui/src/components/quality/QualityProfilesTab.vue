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
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { apiFetch } from '@/lib/api'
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
  const idx = stages.findIndex((s) => s.tiers.some((t) => t.toLowerCase() === lower))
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
      s.tiers.some((t) => t.toLowerCase() === q.name.toLowerCase()),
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
    for (const t of stages[i].tiers) {
      allowedSet.add(t.toLowerCase())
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
      emit('error', `Blocklist sync warning: ${feed.last_error}`)
    } else {
      emit('notify', `Synced ${feed.groups.length} community bad groups.`)
    }
    void runSimulation()
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to update bad-groups feed')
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
      emit('error', `Blocklist sync warning: ${feed.last_error}`)
    } else {
      emit('notify', `Refreshed ${feed.groups.length} community bad groups.`)
    }
    void runSimulation()
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to refresh bad-groups feed')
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
      return 'TV'
    case 'movies':
      return 'Movies'
    case 'anime':
      return 'Anime'
    default:
      return 'Movies & TV'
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
    emit('error', err instanceof Error ? err.message : 'Simulation failed')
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
      emit('error', 'At least one quality tier must remain allowed.')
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
  const globalLim = props.sizeLimits.tiers.find((t) => t.name === tier.name)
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
  if (!allowed.length) return 'No qualities'
  const highest = qualityDisplayLabel(allowed[0].name)
  const lowest = allowed[allowed.length - 1].name
  if (
    allowed.length > 1 &&
    p.cutoff_quality.toLowerCase() === lowest.toLowerCase() &&
    p.cutoff_format_score > 0
  ) {
    return `Up to ${highest}`
  }
  return `Target: ${qualityDisplayLabel(p.cutoff_quality)}`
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
        cutoff_format_score: draft.value.cutoff_format_score,
        min_upgrade_increment: draft.value.min_upgrade_increment,
        qualities: draft.value.qualities,
        format_scores: draft.value.format_scores,
        simple_config: draft.value.simple_config ?? defaultSimpleProfileConfig(draft.value.source),
      }),
    })
    dirty.value = false
    emit('notify', `Saved changes to '${draft.value.name}'.`)
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to save profile')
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
        cutoff_format_score: 10000,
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
    emit('notify', `Created profile '${created.name}'.`)
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to create profile')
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
    emit('notify', `Deleted profile '${target.name}'.`)
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to delete profile')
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
    emit('notify', 'Created custom format.')
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to create custom format')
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
    emit('notify', `${next ? 'Enabled' : 'Disabled'} renaming tag for '${cf.name}'.`)
    emit('reload')
  } catch (err) {
    emit('error', err instanceof Error ? err.message : 'Failed to update custom format')
  } finally {
    togglingFormatId.value = null
  }
}

function sourceBadgeLabel(src: string): string {
  if (src === 'trash') return 'TRaSH'
  if (src === 'profilarr') return 'Profilarr'
  if (src === 'builtin') return 'Built-in'
  if (src === 'simple') return 'Built-in'
  return 'Custom'
}
</script>

<template>
  <div class="space-y-5">
    <!-- Top Profile Selector Bar -->
    <div class="space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex flex-wrap items-center gap-2 min-w-0">
          <span class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
            {{ mode === 'simple' ? 'Simple Profiles' : 'TRaSH / Profilarr' }} ({{ modeProfiles.length }})
          </span>
          <select
            v-if="modeProfiles.length > 1 && !profilesExpanded"
            :value="selectedId"
            aria-label="Select profile"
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
            {{ profilesExpanded ? 'Collapse List' : `Browse All (${modeProfiles.length})` }}
          </Button>
          <div v-if="profilesExpanded && modeProfiles.length > 6" class="relative w-full sm:w-48">
            <Search class="pointer-events-none absolute left-2.5 top-3 sm:top-2 h-3.5 w-3.5 text-muted-foreground" />
            <Input
              v-model="profileSearch"
              placeholder="Filter profiles..."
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
            <span>Show Raw Scores</span>
          </label>
          <Button v-if="mode === 'advanced'" size="sm" variant="outline" @click="emit('openCatalog')">
            <Sparkles class="mr-1.5 h-3.5 w-3.5" />
            Sync from TRaSH / Profilarr
          </Button>
          <Button size="sm" @click="showNewProfile = !showNewProfile">
            <Plus class="mr-1.5 h-3.5 w-3.5" />
            {{ mode === 'simple' ? 'New Simple Profile' : 'New Advanced Profile' }}
          </Button>
        </div>
      </div>

      <!-- Inline New Profile Card -->
      <Card v-if="showNewProfile" class="border-primary/40">
        <CardContent class="p-4 sm:p-5 space-y-3">
          <div v-if="mode === 'simple'" class="space-y-1.5">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              Quick-Fill from Template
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
              <Label class="text-xs">Profile Name</Label>
              <Input
                v-model="newProfileName"
                placeholder="e.g. 1080p Movies, 4K Movies, TV Air-Night"
                class="h-10 sm:h-9 text-base sm:text-sm"
                @keyup.enter="createNewProfile"
              />
            </div>
            <div class="space-y-1">
              <Label class="text-xs">Media Type</Label>
              <select
                v-model="newProfileMediaType"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option value="movies">Movies</option>
                <option value="tv">TV Shows</option>
                <option value="anime">Anime</option>
                <option value="any">Movies &amp; TV</option>
              </select>
            </div>
            <div class="space-y-1">
              <Label class="text-xs">Starting Preset</Label>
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
              Tip: Create separate profiles like <strong>1080p Movies</strong> and <strong>4K Movies</strong> — you can assign either one, or keep <strong>both versions</strong> on any movie or show.
            </p>
            <div class="flex items-center gap-2 shrink-0">
              <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="showNewProfile = false">
                Cancel
              </Button>
              <Button size="sm" class="h-10 sm:h-8" :disabled="saving || !newProfileName.trim()" @click="createNewProfile">
                Create Profile
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>

      <!-- Empty State for Simple Tab -->
      <Card v-if="!modeProfiles.length && mode === 'simple'" class="border-dashed">
        <CardContent class="p-4 sm:p-6 space-y-4">
          <div class="space-y-1">
            <h3 class="text-sm font-semibold">Start with a 1-Click Simple Profile</h3>
            <p class="text-xs text-muted-foreground">
              No regexes or point math — pick any starter below to create it immediately, or click <strong>New Simple Profile</strong> above.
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
            <h3 class="text-sm font-semibold">No TRaSH / Profilarr Profiles Yet</h3>
            <p class="text-xs text-muted-foreground">
              This tab is optional — sync community profiles from TRaSH Guides or Profilarr whenever you want granular Custom Format scoring.
            </p>
          </div>
          <Button size="sm" class="shrink-0" @click="emit('openCatalog')">
            <Sparkles class="mr-1.5 h-3.5 w-3.5" />
            Go to Sync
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
                Simple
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
                {{ simulation?.summary.narrative ?? 'Evaluating profile...' }}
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
                Discard
              </Button>
              <Button v-if="dirty" size="sm" class="h-10 sm:h-8" :disabled="saving" @click="saveProfile">
                <Save class="mr-1.5 h-3.5 w-3.5" />
                Save Changes
              </Button>
              <Button
                size="icon"
                variant="ghost"
                class="size-10 sm:size-8 text-destructive hover:text-destructive"
                :aria-label="`Delete ${draft.name}`"
                title="Delete profile"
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
              <div class="text-xs font-semibold text-emerald-700 dark:text-emerald-400">✓ Will Download</div>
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
                  Nothing allowed
                </span>
              </div>
            </div>

            <div class="rounded-lg border border-border bg-muted/20 p-3 space-y-2">
              <div class="text-xs font-semibold text-destructive">✕ Always Ignored / Blocked</div>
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
              <div class="text-xs font-semibold text-primary">↑ Upgrade Story</div>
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
                    <Badge variant="secondary">Step 1</Badge>
                    <CardTitle class="text-sm">
                      {{ isTvProfile ? 'TV Episode Upgrade Lifecycle' : 'Movie Upgrade Lifecycle' }}
                    </CardTitle>
                  </div>
                  <label class="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer">
                    <input
                      v-model="draft.upgrade_allowed"
                      type="checkbox"
                      class="accent-primary"
                      @change="dirty = true; scheduleSimulation()"
                    />
                    Auto-upgrade over time
                  </label>
                </div>
                <CardDescription class="text-xs">
                  Pick a quick preset or choose where Marquee should <strong>start grabbing</strong> and where it should <strong>stop upgrading</strong>.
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
                            ? '★ Only'
                            : stageState(stage.id) === 'target'
                              ? '★ Finish'
                              : stageState(stage.id) === 'start'
                                ? 'Start'
                                : stageState(stage.id) === 'upgrade'
                                  ? '↑ Step'
                                  : 'Skip'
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
                    <Label class="text-xs font-medium">Start grabbing as soon as available</Label>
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
                    <Label class="text-xs font-medium">Upgrade up to (Finish line)</Label>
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
                  <Badge variant="secondary">Step 2</Badge>
                  <CardTitle class="text-sm">Video Format, Language &amp; Compatibility</CardTitle>
                </div>
                <CardDescription class="text-xs">
                  Keep playback smooth on every TV and streaming box without touching regexes.
                </CardDescription>
              </CardHeader>
              <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0 space-y-4">
                <div class="grid gap-3 sm:grid-cols-2">
                  <div class="min-w-0 space-y-1">
                    <Label class="text-xs font-medium">Video Encoding</Label>
                    <select
                      v-model="draft.simple_config.codec"
                      class="flex h-10 sm:h-9 w-full min-w-0 max-w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                      @change="dirty = true; scheduleSimulation()"
                    >
                      <option value="any">Any (H.264 or H.265 / HEVC)</option>
                      <option value="h264">Prefer H.264 (Best compatibility)</option>
                      <option value="h265">Prefer H.265 / HEVC (Smaller files)</option>
                      <option value="h264_only">H.264 Only (Block H.265 / HEVC)</option>
                    </select>
                  </div>
                  <div class="min-w-0 space-y-1">
                    <Label class="text-xs font-medium">Audio Language</Label>
                    <select
                      v-model="draft.simple_config.language"
                      class="flex h-10 sm:h-9 w-full min-w-0 max-w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                      @change="dirty = true; scheduleSimulation()"
                    >
                      <option value="english_prefer">Prefer English</option>
                      <option value="english_only">English Only (Block foreign-only)</option>
                      <option value="original">Original / Dual Audio</option>
                      <option value="any">Any language</option>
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
                      <div class="text-xs font-semibold">Prefer HDR</div>
                      <div class="text-[11px] text-muted-foreground">Boost HDR10 &amp; Dolby Vision releases when available.</div>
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
                      <div class="text-xs font-semibold">Avoid AV1 &amp; DV-Only</div>
                      <div class="text-[11px] text-muted-foreground">Blocks AV1 and Dolby Vision without HDR10 fallback (prevents purple tint).</div>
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
                      <div class="text-xs font-semibold">Prefer Surround / Atmos</div>
                      <div class="text-[11px] text-muted-foreground">Boost TrueHD Atmos, DTS-HD MA, and Dolby Digital Plus 5.1.</div>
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
                      <div class="text-xs font-semibold">Block Hardcoded Subs, 3D &amp; Disc ISOs</div>
                      <div class="text-[11px] text-muted-foreground">Automatically skips HC, KORSUB, 3D, and raw BR-DISK / ISO images.</div>
                    </div>
                  </label>
                </div>
              </CardContent>
            </Card>

            <!-- Card 3: Release Groups & Auto-Updating Community Blocklist -->
            <Card class="overflow-hidden">
              <CardHeader class="p-4 pb-3 sm:p-6 sm:pb-3">
                <div class="flex items-center gap-2">
                  <Badge variant="secondary">Step 3</Badge>
                  <CardTitle class="text-sm">Release Groups &amp; Bad-Group Protection</CardTitle>
                </div>
                <CardDescription class="text-xs">
                  Automatically skip known low-quality or broken re-encodes using an auto-updating community feed, plus your own custom overrides.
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
                        <span class="text-xs font-semibold">Auto-block known low-quality release groups</span>
                        <Badge variant="outline" class="text-[10px]">
                          <ShieldAlert class="mr-1 size-3" />
                          {{ badGroupsFeed.groups.length }} groups active
                        </Badge>
                      </div>
                      <p class="text-[11px] text-muted-foreground mt-0.5">
                        Applies to retail tiers (SD–4K) so opt-in CAM / Telesync / Screener rips aren't blocked. Manual avoided groups below still apply everywhere.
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
                      <option value="trash">TRaSH Guides (Recommended)</option>
                      <option value="dictionarry">Dictionarry / Profilarr (Stricter)</option>
                      <option value="both">Both Combined (Strictest)</option>
                      <option value="custom">Custom URL (JSON / YAML / txt)</option>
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
                      Refresh Now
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
                      Save &amp; Sync
                    </Button>
                  </div>

                  <div class="flex flex-wrap items-center justify-between gap-2 text-[11px] text-muted-foreground">
                    <span>
                      {{
                        badGroupsFeed.last_synced_at
                          ? `Last synced: ${new Date(badGroupsFeed.last_synced_at).toLocaleString()}`
                          : 'Using built-in seed until first sync — click Refresh Now to pull live.'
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
                    <Label class="text-xs font-medium">Extra Groups to Always Avoid</Label>
                    <div class="flex gap-1.5">
                      <Input
                        v-model="avoidGroupInput"
                        placeholder="e.g. YTS, MeGusta"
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
                        Add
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
                          :aria-label="`Remove ${grp}`"
                          @click="removeGroupChip('avoid_groups', grp)"
                        >
                          <X class="size-3" />
                        </button>
                      </Badge>
                      <span v-if="!draft.simple_config.avoid_groups.length" class="text-[11px] text-muted-foreground">
                        None added
                      </span>
                    </div>
                  </div>

                  <div class="min-w-0 space-y-2">
                    <Label class="text-xs font-medium">Favorite Groups to Prefer</Label>
                    <div class="flex gap-1.5">
                      <Input
                        v-model="preferGroupInput"
                        placeholder="e.g. FLUX, NTb, FraMeSToR"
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
                        Add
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
                          :aria-label="`Remove ${grp}`"
                          @click="removeGroupChip('prefer_groups', grp)"
                        >
                          <X class="size-3" />
                        </button>
                      </Badge>
                      <span v-if="!draft.simple_config.prefer_groups.length" class="text-[11px] text-muted-foreground">
                        Overrides community blocklist if needed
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
                  <Badge variant="secondary">Step 1</Badge>
                  <CardTitle class="text-sm">Allowed Qualities &amp; Upgrade Target</CardTitle>
                </div>
                <label class="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer">
                  <input
                    v-model="draft.upgrade_allowed"
                    type="checkbox"
                    class="accent-primary"
                    @change="dirty = true; scheduleSimulation()"
                  />
                  Allow automatic upgrades
                </label>
              </div>
              <CardDescription class="text-xs">
                Ordered highest to lowest priority. Check qualities to allow, and click <strong>Set Target</strong> to move the upgrade finish line.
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
                      ★ Upgrade Target
                    </Badge>
                    <Badge
                      v-if="tierSizeHint(tier).isOverride"
                      variant="outline"
                      class="text-[10px] border-amber-500/40 text-amber-400"
                    >
                      Custom Limits
                    </Badge>
                  </div>
                  <div class="flex flex-wrap items-center gap-2 shrink-0">
                    <span class="text-[11px] text-muted-foreground">
                      {{ tierSizeHint(tier).label }}
                    </span>
                    <Button
                      v-if="tier.allowed && (showRawScores || tierSizeHint(tier).isOverride)"
                      size="sm"
                      variant="ghost"
                      class="h-6 px-2 text-[11px]"
                      @click="editingLimitsTier = editingLimitsTier === tier.name ? null : tier.name"
                    >
                      {{ editingLimitsTier === tier.name ? 'Hide Limits' : 'Limits' }}
                    </Button>
                    <Button
                      v-if="tier.allowed && tier.name !== draft.cutoff_quality"
                      size="sm"
                      variant="outline"
                      class="h-6 px-2 text-[11px]"
                      @click="setCutoff(tier.name)"
                    >
                      Set Target
                    </Button>
                  </div>
                </div>

                <div
                  v-if="editingLimitsTier === tier.name"
                  class="grid grid-cols-1 gap-2 border-t border-border/60 pt-2 sm:grid-cols-3"
                >
                  <div class="space-y-1">
                    <Label class="text-[11px] text-muted-foreground">Min MB/min (blank = global)</Label>
                    <Input
                      type="number"
                      min="0"
                      step="1"
                      :model-value="tier.min_mb_per_min ?? ''"
                      placeholder="Global default"
                      class="h-9 sm:h-7 text-base sm:text-xs font-mono"
                      @update:model-value="updateTierLimit(idx, 'min_mb_per_min', String($event ?? ''))"
                    />
                  </div>
                  <div class="space-y-1">
                    <Label class="text-[11px] text-muted-foreground">Max MB/min (blank = global)</Label>
                    <Input
                      type="number"
                      min="0"
                      step="1"
                      :model-value="tier.max_mb_per_min ?? ''"
                      placeholder="Global default"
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
                      Reset to Global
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
                  <Badge variant="secondary">Step 2</Badge>
                  <CardTitle class="text-sm">Preferences &amp; Rules</CardTitle>
                </div>
                <Button
                  v-if="showRawScores"
                  size="sm"
                  variant="outline"
                  class="h-10 sm:h-7 text-xs"
                  @click="showNewFormat = !showNewFormat"
                >
                  <Plus class="mr-1 h-3 w-3" />
                  New Regex Format
                </Button>
              </div>
              <CardDescription class="text-xs">
                Plain-English preferences for audio, HDR, release groups, and blocked formats. Only rules active on this profile are shown by default — toggle <strong>All</strong> to enable more.
              </CardDescription>
            </CardHeader>
            <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
              <!-- Advanced Raw Thresholds -->
              <div
                v-if="showRawScores"
                class="grid gap-3 sm:grid-cols-3 rounded-lg border border-border bg-muted/20 p-3"
              >
                <div class="space-y-1">
                  <Label class="text-xs font-medium">Minimum Score to Grab</Label>
                  <Input
                    v-model.number="draft.min_format_score"
                    type="number"
                    class="h-10 sm:h-8 text-base sm:text-xs font-mono"
                    @input="dirty = true; scheduleSimulation()"
                  />
                  <p class="text-[11px] text-muted-foreground">Rejects releases below this score.</p>
                </div>
                <div class="space-y-1">
                  <Label class="text-xs font-medium">Upgrade Until Score</Label>
                  <Input
                    v-model.number="draft.cutoff_format_score"
                    type="number"
                    class="h-10 sm:h-8 text-base sm:text-xs font-mono"
                    @input="dirty = true; scheduleSimulation()"
                  />
                  <p class="text-[11px] text-muted-foreground">Stops upgrading once reached.</p>
                </div>
                <div class="space-y-1">
                  <Label class="text-xs font-medium">Min Upgrade Score Gain</Label>
                  <Input
                    v-model.number="draft.min_upgrade_increment"
                    type="number"
                    class="h-10 sm:h-8 text-base sm:text-xs font-mono"
                    @input="dirty = true; scheduleSimulation()"
                  />
                  <p class="text-[11px] text-muted-foreground">Smallest score jump to upgrade.</p>
                </div>
              </div>

              <!-- Optional New Custom Format Creator (Advanced) -->
              <div
                v-if="showRawScores && showNewFormat"
                class="rounded-lg border border-primary/40 bg-muted/20 p-3 space-y-2.5"
              >
                <div class="text-xs font-semibold">Create Custom Format</div>
                <div class="grid gap-2 sm:grid-cols-2">
                  <Input
                    v-model="newFormatName"
                    placeholder="Format name (e.g. IMAX Enhanced)"
                    class="h-10 sm:h-8 text-base sm:text-xs"
                  />
                  <select
                    v-model="newFormatType"
                    class="flex h-10 sm:h-8 w-full rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  >
                    <option value="release_title">Release Title Regex</option>
                    <option value="release_group">Release Group</option>
                    <option value="hdr">HDR / DV</option>
                    <option value="audio_codec">Audio Codec</option>
                    <option value="video_codec">Video Codec</option>
                    <option value="edition">Edition</option>
                  </select>
                </div>
                <Input
                  v-model="newFormatPattern"
                  placeholder="Regex or token (e.g. \bIMAX\b)"
                  class="h-10 sm:h-8 text-base sm:text-xs font-mono"
                />
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="flex flex-wrap items-center gap-3">
                    <label class="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer">
                      <input v-model="newFormatNegate" type="checkbox" class="accent-primary" />
                      Negate (match when NOT present)
                    </label>
                    <label class="flex items-center gap-1.5 text-xs text-muted-foreground cursor-pointer">
                      <input v-model="newFormatIncludeWhenRenaming" type="checkbox" class="accent-primary" />
                      Include when renaming
                    </label>
                  </div>
                  <Button size="sm" class="h-10 sm:h-7 text-xs" :disabled="saving" @click="createCustomFormat">
                    Add Format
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
                      placeholder="Search rules (e.g. HDR, Atmos, AV1, Remux)..."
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
                    {{ allGroupsExpanded ? 'Collapse all' : 'Expand all' }}
                  </Button>
                </div>

                <div class="scrollbar-none flex items-center gap-1.5 overflow-x-auto pb-0.5">
                  <button
                    v-for="pill in ([
                      { key: 'active', label: `Active (${activeFormatCount})` },
                      { key: 'preferred', label: `Preferred (${preferredFormatCount})` },
                      { key: 'blocked', label: `Blocked / Avoid (${blockedFormatCount})` },
                      { key: 'all', label: `All (${formats.length})` },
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
                <p v-if="formatSearch.trim()">No rules match “{{ formatSearch }}”.</p>
                <p v-else>No rules in this filter. Switch to <strong>All</strong> to enable rules on this profile.</p>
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
                      {{ group.preferredCount }} preferred
                    </span>
                    <span v-if="group.preferredCount > 0 && group.blockedCount > 0" class="text-muted-foreground">·</span>
                    <span v-if="group.blockedCount > 0" class="text-destructive font-medium">
                      {{ group.blockedCount }} blocked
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
                          Rename
                        </Badge>
                      </div>
                      <div
                        v-if="cf.description && !showRawScores"
                        class="text-[11px] text-muted-foreground truncate"
                      >
                        {{ cf.description }}
                      </div>
                      <div v-if="showRawScores" class="flex flex-wrap items-center gap-3 text-[11px] font-mono text-muted-foreground mt-0.5">
                        <span>{{ cf.source }} · {{ cf.conditions.length }} condition(s)</span>
                        <label class="inline-flex cursor-pointer items-center gap-1 font-sans">
                          <input
                            type="checkbox"
                            class="accent-primary"
                            :checked="cf.include_when_renaming"
                            :disabled="togglingFormatId === cf.id"
                            @change="toggleFormatIncludeWhenRenaming(cf)"
                          />
                          <span>Include when renaming</span>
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
                  <Badge variant="secondary">Live Preview</Badge>
                  <CardTitle class="text-sm">What Happens to Real Releases?</CardTitle>
                </div>
                <span v-if="simulating" class="text-[11px] text-muted-foreground">Updating...</span>
              </div>
              <CardDescription class="text-xs">
                Evaluated live by Marquee's real scorer against sample indexer releases (plus any release you paste below).
              </CardDescription>
            </CardHeader>
            <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0 space-y-3">
              <!-- Optional Custom Release Input -->
              <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:gap-1.5">
                <Input
                  v-model="customReleaseTitle"
                  placeholder="Test any release name..."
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
                      title="Size in GB"
                    />
                    <span class="pointer-events-none absolute right-2 top-3 sm:top-2 text-[10px] text-muted-foreground">
                      GB
                    </span>
                  </div>
                  <Button size="sm" variant="outline" class="h-10 sm:h-8 px-3 sm:px-2.5 shrink-0 text-xs" @click="runSimulation">
                    <FlaskConical class="mr-1 h-3.5 w-3.5" />
                    Test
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
                  Marquee Would Grab First: {{ simulation.best_pick.quality_label }} ({{ simulation.best_pick.size_gb }} GB)
                </div>
                <div class="text-[11px] font-mono text-muted-foreground truncate">
                  {{ simulation.best_pick.raw_title }}
                </div>
              </div>
              <div
                v-else-if="simulation"
                class="rounded-lg border border-destructive/40 bg-destructive/10 p-3 text-xs text-destructive"
              >
                No sample release would be grabbed with your current rules.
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
                          · Score {{ rel.custom_format_score > 0 ? '+' : '' }}{{ rel.custom_format_score }}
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
                      {{ rel.is_best_pick ? '#1 Best Pick' : rel.accepted ? `Accepted (#${rel.rank})` : 'Blocked' }}
                    </Badge>
                  </div>
                  <div class="text-[11px] pt-1 border-t border-border/60">
                    <span v-if="!rel.accepted" class="text-destructive">
                      {{ rel.rejection_reasons[0] }}
                    </span>
                    <span v-else-if="rel.matched_formats.length" class="text-muted-foreground">
                      Matches:
                      <span
                        v-for="(mf, i) in rel.matched_formats"
                        :key="mf.id"
                        :class="mf.score > 0 ? 'text-emerald-700 dark:text-emerald-400' : mf.score < 0 ? 'text-amber-700 dark:text-amber-400' : ''"
                      >
                        {{ mf.name }}<template v-if="showRawScores"> ({{ mf.score > 0 ? '+' : '' }}{{ mf.score }})</template><template v-if="i < rel.matched_formats.length - 1"> · </template>
                      </span>
                    </span>
                    <span v-else class="text-muted-foreground">Clean baseline release</span>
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
        aria-label="Unsaved profile changes"
        class="sticky bottom-3 z-30 flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between rounded-xl border border-primary/50 bg-card/95 backdrop-blur px-4 py-3 shadow-lg"
      >
        <div class="min-w-0">
          <div class="text-xs font-semibold">Unsaved changes to “{{ draft.name }}”</div>
          <div class="text-[11px] text-muted-foreground">
            Click Save Changes to apply these rules to automatic searches and upgrades.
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
            Discard
          </Button>
          <Button
            type="button"
            size="sm"
            class="h-10 sm:h-8 flex-1 sm:flex-none"
            :disabled="saving"
            @click="saveProfile"
          >
            <Save class="mr-1.5 h-3.5 w-3.5" />
            Save Changes
          </Button>
        </div>
      </div>
    </template>
  </div>
</template>

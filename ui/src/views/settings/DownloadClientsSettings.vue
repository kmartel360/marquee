<script setup lang="ts">
import {
  Ban,
  ChevronDown,
  ChevronRight,
  Clock,
  Download,
  FolderSync,
  HardDrive,
  Pencil,
  Plus,
  RefreshCw,
  Trash2,
  X,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

interface DownloadClientItem {
  id: string
  name: string
  client_type: string
  protocol: string
  base_url: string
  username: string | null
  has_secret: boolean
  category_movies: string
  category_tv: string
  category_anime: string
  tags: string[]
  priority: number
  enabled: boolean
  remove_completed?: boolean
  remove_failed?: boolean
  add_paused: boolean
  ignore_tls_errors: boolean
  seed_relocate_path: string | null
  last_error: string | null
}

interface AutomationConfig {
  cdh_enabled: boolean
  cdh_interval_secs: number
  auto_fallback_on_failure: boolean
  max_import_retries: number
  rss_enabled: boolean
  rss_interval_secs: number
  sweep_enabled: boolean
  upgrade_sweep_enabled: boolean
  sweep_interval_secs: number
  sweep_batch_size: number
  sweep_cooldown_hours: number
  max_active_downloads: number
  max_auto_grabs_per_hour: number
  default_seed_ratio_limit: number | null
  default_seed_time_limit_mins: number | null
  warn_on_copy_fallback: boolean
  malware_blocker_enabled: boolean
  blocked_extensions: string[]
  block_no_video_torrents: boolean
  stalled_cleanup_enabled: boolean
  max_stalled_mins: number
  max_metadata_mins: number
  protocol_preference: string
  broadcast_pre_air_guard_enabled: boolean
  cross_seed_webhook_url: string | null
  has_cross_seed_api_key?: boolean
}

interface DelayProfileItem {
  id: string
  name: string
  priority: number
  enabled: boolean
  is_default: boolean
  preferred_protocol: 'usenet' | 'torrent' | 'none'
  usenet_delay_mins: number
  torrent_delay_mins: number
  fallback_protocol_delay_mins: number
  min_usenet_age_mins: number
  bypass_if_highest_quality: boolean
  bypass_if_above_cf_score: number | null
  tags: string[]
}

interface RemoteMapping {
  id: string
  host: string
  remote_path: string
  local_path: string
}

interface BlocklistItem {
  id: string
  protocol: string
  release_title: string
  reason: string
  created_at: string
}

interface QueueItem {
  client_id: string
  client_name: string
  client_type: string
  protocol: string
  external_id: string
  title: string
  category: string | null
  status: string
  size_bytes: number
  remaining_bytes: number
  progress_pct: number
  download_speed_bps: number
  eta_seconds: number | null
  remote_output_path: string | null
  mapped_output_path: string | null
  error_message: string | null
}

interface QueueResponse {
  clients: {
    client_id: string
    client_name: string
    ok: boolean
    items_count: number
    error: string | null
  }[]
  items: QueueItem[]
}

type DownloadClientsTab = 'clients' | 'seeding' | 'delay' | 'queue' | 'mappings'
const activeTab = ref<DownloadClientsTab>('clients')
const downloadClientTabs = computed<PageTabItem<DownloadClientsTab>[]>(() => [
  { id: 'clients', label: 'Clients', icon: Download, count: clients.value.length },
  { id: 'seeding', label: 'Torrent & Seeding', icon: HardDrive },
  { id: 'delay', label: 'Delay Profiles', icon: Clock, count: delayProfiles.value.length },
  { id: 'queue', label: 'Live Queue', icon: RefreshCw },
  { id: 'mappings', label: 'Path Mappings & Blocklist', icon: FolderSync },
])

function selectTab(next: DownloadClientsTab) {
  activeTab.value = next
  if (next === 'queue') {
    refreshQueue()
  }
}
const clients = ref<DownloadClientItem[]>([])
const mappings = ref<RemoteMapping[]>([])
const blocklist = ref<BlocklistItem[]>([])
const queue = ref<QueueResponse | null>(null)
const automationCfg = ref<AutomationConfig | null>(null)
const delayProfiles = ref<DelayProfileItem[]>([])
const savingSeeding = ref(false)
const defaultSeedRatio = ref<string>('')
const defaultSeedTimeMins = ref<string>('')
const warnOnCopyFallback = ref(true)
const malwareBlockerEnabled = ref(true)
const blockedExtensions = ref<string[]>([])
const newBlockedExt = ref('')
const blockNoVideoTorrents = ref(true)
const stalledCleanupEnabled = ref(false)
const maxStalledMins = ref(120)
const maxMetadataMins = ref(20)
const protocolPreference = ref<'score_only' | 'usenet_first' | 'torrent_first'>('score_only')
const broadcastPreAirGuard = ref(true)
const crossSeedWebhookUrl = ref('')
const crossSeedApiKey = ref('')
const hasCrossSeedApiKey = ref(false)
const clearCrossSeedApiKey = ref(false)
const clientStatusOverrides = ref<Record<string, { ok: boolean; error: string | null }>>({})
const testingClientId = ref<string | null>(null)

function getClientStatus(c: DownloadClientItem): {
  state: 'disabled' | 'ok' | 'error' | 'checking' | 'unknown'
  label: string
  error: string | null
} {
  if (!c.enabled) {
    return { state: 'disabled', label: 'Disabled', error: null }
  }
  const override = clientStatusOverrides.value[c.id]
  if (override) {
    return override.ok
      ? { state: 'ok', label: 'Working', error: null }
      : { state: 'error', label: 'Not Working', error: override.error }
  }
  const qClient = queue.value?.clients.find((qc) => qc.client_id === c.id)
  if (qClient) {
    return qClient.ok
      ? { state: 'ok', label: 'Working', error: null }
      : { state: 'error', label: 'Not Working', error: qClient.error }
  }
  if (loadingQueue.value) {
    return { state: 'checking', label: 'Checking…', error: null }
  }
  if (c.last_error) {
    return { state: 'error', label: 'Not Working', error: c.last_error }
  }
  return { state: 'unknown', label: 'Untested', error: null }
}

// Delay Profile Editor State
const editingDelayId = ref<string | null>(null)
const editingDelayIsDefault = ref(false)
const dpName = ref('Default')
const dpPriority = ref(10)
const dpEnabled = ref(true)
const dpPreferredProtocol = ref<'usenet' | 'torrent' | 'none'>('usenet')
const dpFallbackDelayMins = ref(60)
const dpQualityPreset = ref<'0' | '60' | '180' | '360' | 'custom'>('0')
const dpUsenetDelayMins = ref(0)
const dpTorrentDelayMins = ref(0)
const dpMinUsenetAgeMins = ref(15)
const dpBypassHighest = ref(true)
const dpBypassCfScore = ref('')
const dpTagsText = ref('')
const savingDelay = ref(false)

const liveDelaySummary = computed(() => {
  const parts: string[] = []
  if (dpPreferredProtocol.value === 'usenet') {
    parts.push(
      dpFallbackDelayMins.value > 0
        ? `Prefer Paid NZB (Usenet); hold Torrents for ${dpFallbackDelayMins.value}m before falling back.`
        : 'Prefer Paid NZB (Usenet) with no fallback delay.',
    )
  } else if (dpPreferredProtocol.value === 'torrent') {
    parts.push(
      dpFallbackDelayMins.value > 0
        ? `Prefer Torrents; hold Usenet for ${dpFallbackDelayMins.value}m before falling back.`
        : 'Prefer Torrents with no fallback delay.',
    )
  } else {
    parts.push('Best quality & custom format score wins regardless of protocol.')
  }
  const maxQual = Math.max(dpUsenetDelayMins.value || 0, dpTorrentDelayMins.value || 0)
  if (maxQual > 0) {
    const bypassNote = dpBypassHighest.value ? ' (instantly bypassed once quality meets cutoff)' : ''
    parts.push(`Wait up to ${maxQual}m for a better quality release${bypassNote}.`)
  } else {
    parts.push('Grab eligible releases immediately without waiting for upgrades.')
  }
  if (dpMinUsenetAgeMins.value > 0) {
    parts.push(`Wait ${dpMinUsenetAgeMins.value}m after publish for Usenet propagation.`)
  }
  if (broadcastPreAirGuard.value) {
    parts.push('Block pre-air broadcast TV releases until TVMaze airstamp passes (streaming drops unaffected).')
  }
  return parts.join(' ')
})

function selectDelayProfile(p: DelayProfileItem) {
  editingDelayId.value = p.id
  editingDelayIsDefault.value = p.is_default
  dpName.value = p.name
  dpPriority.value = p.priority
  dpEnabled.value = p.enabled
  dpPreferredProtocol.value = p.preferred_protocol
  dpFallbackDelayMins.value = p.fallback_protocol_delay_mins
  dpUsenetDelayMins.value = p.usenet_delay_mins
  dpTorrentDelayMins.value = p.torrent_delay_mins
  dpMinUsenetAgeMins.value = p.min_usenet_age_mins
  dpBypassHighest.value = p.bypass_if_highest_quality
  dpBypassCfScore.value = p.bypass_if_above_cf_score != null ? String(p.bypass_if_above_cf_score) : ''
  dpTagsText.value = p.tags.join(', ')
  if (p.usenet_delay_mins === p.torrent_delay_mins && [0, 60, 180, 360].includes(p.usenet_delay_mins)) {
    dpQualityPreset.value = String(p.usenet_delay_mins) as '0' | '60' | '180' | '360'
  } else {
    dpQualityPreset.value = 'custom'
  }
}

function startNewDelayProfile() {
  editingDelayId.value = null
  editingDelayIsDefault.value = false
  dpName.value = ''
  dpPriority.value = 10
  dpEnabled.value = true
  dpPreferredProtocol.value = 'usenet'
  dpFallbackDelayMins.value = 60
  dpQualityPreset.value = '180'
  dpUsenetDelayMins.value = 180
  dpTorrentDelayMins.value = 180
  dpMinUsenetAgeMins.value = 15
  dpBypassHighest.value = true
  dpBypassCfScore.value = ''
  dpTagsText.value = ''
}

function applyQualityPreset(preset: '0' | '60' | '180' | '360' | 'custom') {
  dpQualityPreset.value = preset
  if (preset !== 'custom') {
    const mins = Number.parseInt(preset, 10)
    dpUsenetDelayMins.value = mins
    dpTorrentDelayMins.value = mins
  }
}

async function saveDelayProfile() {
  savingDelay.value = true
  error.value = null
  notice.value = null
  try {
    const tags = editingDelayIsDefault.value
      ? []
      : dpTagsText.value
          .split(',')
          .map((t) => t.trim())
          .filter(Boolean)
    const cfThresh =
      dpBypassCfScore.value.trim() === '' ? null : Number.parseInt(dpBypassCfScore.value, 10)
    const payload = {
      name: dpName.value.trim() || 'Delay Profile',
      priority: Number(dpPriority.value) || 10,
      enabled: dpEnabled.value,
      preferred_protocol: dpPreferredProtocol.value,
      usenet_delay_mins: Number(dpUsenetDelayMins.value) || 0,
      torrent_delay_mins: Number(dpTorrentDelayMins.value) || 0,
      fallback_protocol_delay_mins: Number(dpFallbackDelayMins.value) || 0,
      min_usenet_age_mins: Number(dpMinUsenetAgeMins.value) || 0,
      bypass_if_highest_quality: dpBypassHighest.value,
      bypass_if_above_cf_score: cfThresh !== null && Number.isFinite(cfThresh) ? cfThresh : null,
      tags,
    }
    const isEdit = Boolean(editingDelayId.value)
    const saved = await apiFetch<DelayProfileItem>(
      isEdit
        ? `/api/v1/settings/delay-profiles/${encodeURIComponent(editingDelayId.value!)}`
        : '/api/v1/settings/delay-profiles',
      {
        method: isEdit ? 'PUT' : 'POST',
        body: JSON.stringify(payload),
      },
    )
    // Also persist broadcast_pre_air_guard_enabled if automation config is loaded
    if (automationCfg.value && automationCfg.value.broadcast_pre_air_guard_enabled !== broadcastPreAirGuard.value) {
      automationCfg.value = await apiFetch<AutomationConfig>('/api/v1/settings/automation', {
        method: 'PUT',
        body: JSON.stringify({
          ...automationCfg.value,
          broadcast_pre_air_guard_enabled: broadcastPreAirGuard.value,
        }),
      })
    }
    notice.value = isEdit ? `Delay profile "${saved.name}" updated.` : `Delay profile "${saved.name}" created.`
    await loadAll()
    selectDelayProfile(saved)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save delay profile'
  } finally {
    savingDelay.value = false
  }
}

async function deleteDelayProfile(p: DelayProfileItem) {
  if (p.is_default) return
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/settings/delay-profiles/${encodeURIComponent(p.id)}`, { method: 'DELETE' })
    if (editingDelayId.value === p.id) {
      editingDelayId.value = null
    }
    notice.value = `Deleted delay profile "${p.name}".`
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete delay profile'
  }
}
const loadingQueue = ref(false)
const deleteQueueFiles = ref(false)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)
const prowlarrConfigured = ref(false)
const syncingProwlarr = ref(false)
const syncWarnings = ref<string[]>([])

type DownloadClientKind =
  | 'qbittorrent'
  | 'transmission'
  | 'deluge'
  | 'rtorrent'
  | 'torrent_blackhole'
  | 'sabnzbd'
  | 'nzbget'
  | 'usenet_blackhole'

// Add / Edit Client Modal
const showClientModal = ref(false)
const editingClientId = ref<string | null>(null)
const editingHasSecret = ref(false)
const clientType = ref<DownloadClientKind>('qbittorrent')
const qbitAuthMode = ref<'api_key' | 'login'>('api_key')
const categoriesExpanded = ref(false)
const advancedExpanded = ref(false)
const name = ref('qBittorrent')
const baseUrl = ref('http://qbittorrent:8080')
const username = ref('')
const secret = ref('')
const catMovies = ref('marquee-movies')
const catTv = ref('marquee-tv')
const catAnime = ref('marquee-anime')
const tagsText = ref('')
const priority = ref(1)
const enabled = ref(true)
const removeCompleted = ref(true)
const removeFailed = ref(true)
const addPaused = ref(false)
const ignoreTls = ref(false)
const seedRelocatePath = ref('')
const clearSecret = ref(false)
const testing = ref(false)
const saving = ref(false)
const modalError = ref<string | null>(null)
const modalNotice = ref<string | null>(null)

// Remote Path Mapping Form
const mapHost = ref('*')
const mapRemote = ref('/downloads')
const mapLocal = ref('/data/downloads')

interface ClientPresetInfo {
  label: string
  protocol: 'torrent' | 'usenet'
  defaultUrl: string
  needsUser: boolean
  needsSecret: boolean
  defaultUser: string
  secretLabel: string
  isBlackhole?: boolean
  supportsRelocate?: boolean
}

const presets: Record<DownloadClientKind, ClientPresetInfo> = {
  qbittorrent: {
    label: 'qBittorrent',
    protocol: 'torrent',
    defaultUrl: 'http://qbittorrent:8080',
    needsUser: true,
    needsSecret: true,
    defaultUser: 'admin',
    secretLabel: 'Password',
    supportsRelocate: true,
  },
  transmission: {
    label: 'Transmission',
    protocol: 'torrent',
    defaultUrl: 'http://transmission:9091',
    needsUser: true,
    needsSecret: true,
    defaultUser: 'admin',
    secretLabel: 'Password',
    supportsRelocate: true,
  },
  deluge: {
    label: 'Deluge Web',
    protocol: 'torrent',
    defaultUrl: 'http://deluge:8112',
    needsUser: false,
    needsSecret: true,
    defaultUser: '',
    secretLabel: 'Web UI Password',
    supportsRelocate: true,
  },
  rtorrent: {
    label: 'rTorrent / ruTorrent',
    protocol: 'torrent',
    defaultUrl: 'http://rtorrent:8080/RPC2',
    needsUser: true,
    needsSecret: true,
    defaultUser: '',
    secretLabel: 'HTTP Password (Optional)',
    supportsRelocate: true,
  },
  torrent_blackhole: {
    label: 'Torrent Blackhole',
    protocol: 'torrent',
    defaultUrl: '/downloads/blackhole/torrents',
    needsUser: false,
    needsSecret: false,
    defaultUser: '',
    secretLabel: '',
    isBlackhole: true,
  },
  sabnzbd: {
    label: 'SABnzbd',
    protocol: 'usenet',
    defaultUrl: 'http://sabnzbd:8080',
    needsUser: false,
    needsSecret: true,
    defaultUser: '',
    secretLabel: 'API Key',
  },
  nzbget: {
    label: 'NZBGet',
    protocol: 'usenet',
    defaultUrl: 'http://nzbget:6789',
    needsUser: true,
    needsSecret: true,
    defaultUser: 'nzbget',
    secretLabel: 'Control Password',
  },
  usenet_blackhole: {
    label: 'Usenet Blackhole',
    protocol: 'usenet',
    defaultUrl: '/downloads/blackhole/nzb',
    needsUser: false,
    needsSecret: false,
    defaultUser: '',
    secretLabel: '',
    isBlackhole: true,
  },
}

const torrentClientKinds: DownloadClientKind[] = [
  'qbittorrent',
  'transmission',
  'deluge',
  'rtorrent',
  'torrent_blackhole',
]
const usenetClientKinds: DownloadClientKind[] = ['sabnzbd', 'nzbget', 'usenet_blackhole']

const activePreset = computed(() => presets[clientType.value])
const isBlackholeClient = computed(() => Boolean(activePreset.value.isBlackhole))
const showUsernameField = computed(() => {
  if (isBlackholeClient.value) return false
  if (clientType.value === 'qbittorrent') return qbitAuthMode.value === 'login'
  return activePreset.value.needsUser
})
const activeSecretLabel = computed(() => {
  if (clientType.value === 'qbittorrent' && qbitAuthMode.value === 'api_key') {
    return 'API Key'
  }
  return activePreset.value.secretLabel
})
const parsedTagsCount = computed(
  () =>
    tagsText.value
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean).length,
)
const categoriesSummary = computed(() => {
  const m = catMovies.value.trim() || '—'
  const t = catTv.value.trim() || '—'
  const a = catAnime.value.trim() || '—'
  return `${m} · ${t} · ${a}`
})
const advancedSummary = computed(() => {
  const parts: string[] = []
  if (removeCompleted.value && removeFailed.value) {
    parts.push('Auto-remove completed & failed')
  } else if (removeCompleted.value) {
    parts.push('Auto-remove completed')
  } else if (removeFailed.value) {
    parts.push('Auto-remove failed')
  }
  if (!isBlackholeClient.value && addPaused.value) parts.push('Add paused')
  if (!isBlackholeClient.value && ignoreTls.value) parts.push('Self-signed TLS')
  if (activePreset.value.supportsRelocate && seedRelocatePath.value.trim()) {
    parts.push('Seed relocation')
  }
  return parts.length > 0 ? parts.join(' · ') : 'Default behavior'
})

function setQbitAuthMode(mode: 'api_key' | 'login') {
  qbitAuthMode.value = mode
  if (mode === 'api_key') {
    username.value = ''
  } else if (!username.value.trim()) {
    username.value = 'admin'
  }
}

function selectPreset(kind: DownloadClientKind) {
  if (editingClientId.value) return
  clientType.value = kind
  const info = presets[kind]
  name.value = info.label
  baseUrl.value = info.defaultUrl
  if (kind === 'qbittorrent') {
    qbitAuthMode.value = 'api_key'
    username.value = ''
  } else {
    username.value = info.defaultUser
  }
  secret.value = ''
  clearSecret.value = false
  if (info.isBlackhole) {
    seedRelocatePath.value =
      kind === 'torrent_blackhole'
        ? '/downloads/completed/torrents'
        : '/downloads/completed/usenet'
  } else {
    seedRelocatePath.value = ''
  }
}

function openAddModal() {
  editingClientId.value = null
  editingHasSecret.value = false
  clearSecret.value = false
  categoriesExpanded.value = false
  advancedExpanded.value = false
  modalError.value = null
  modalNotice.value = null
  selectPreset('qbittorrent')
  catMovies.value = 'marquee-movies'
  catTv.value = 'marquee-tv'
  catAnime.value = 'marquee-anime'
  tagsText.value = ''
  priority.value = 1
  enabled.value = true
  removeCompleted.value = true
  removeFailed.value = true
  addPaused.value = false
  ignoreTls.value = false
  showClientModal.value = true
}

function openEditModal(c: DownloadClientItem) {
  const validKind = (Object.keys(presets) as DownloadClientKind[]).includes(
    c.client_type as DownloadClientKind,
  )
    ? (c.client_type as DownloadClientKind)
    : 'qbittorrent'

  editingClientId.value = c.id
  editingHasSecret.value = c.has_secret
  clearSecret.value = false
  categoriesExpanded.value = false
  advancedExpanded.value = false
  modalError.value = null
  modalNotice.value = null
  clientType.value = validKind
  name.value = c.name
  baseUrl.value = c.base_url
  username.value = c.username ?? ''
  if (validKind === 'qbittorrent') {
    qbitAuthMode.value = !c.username && c.has_secret ? 'api_key' : 'login'
  }
  secret.value = ''
  catMovies.value = c.category_movies
  catTv.value = c.category_tv
  catAnime.value = c.category_anime
  tagsText.value = (c.tags ?? []).join(', ')
  priority.value = c.priority
  enabled.value = c.enabled
  removeCompleted.value = c.remove_completed ?? true
  removeFailed.value = c.remove_failed ?? true
  addPaused.value = c.add_paused
  ignoreTls.value = c.ignore_tls_errors
  seedRelocatePath.value = c.seed_relocate_path ?? ''
  showClientModal.value = true
}

function closeClientModal() {
  showClientModal.value = false
  editingClientId.value = null
  modalError.value = null
  modalNotice.value = null
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && showClientModal.value) {
    closeClientModal()
  }
}

async function loadAll() {
  error.value = null
  try {
    const [c, m, b, pw, autoCfg, dps] = await Promise.all([
      apiFetch<DownloadClientItem[]>('/api/v1/downloads/clients'),
      apiFetch<RemoteMapping[]>('/api/v1/downloads/mappings'),
      apiFetch<BlocklistItem[]>('/api/v1/downloads/blocklist'),
      apiFetch<{ base_url: string; has_api_key: boolean }>('/api/v1/indexers/prowlarr').catch(() => null),
      apiFetch<AutomationConfig>('/api/v1/settings/automation').catch(() => null),
      apiFetch<DelayProfileItem[]>('/api/v1/settings/delay-profiles').catch(() => []),
    ])
    clients.value = c
    mappings.value = m
    blocklist.value = b
    prowlarrConfigured.value = Boolean(pw?.base_url && pw?.has_api_key)
    delayProfiles.value = dps
    if (dps.length > 0 && !editingDelayId.value) {
      const def = dps.find((d) => d.is_default) ?? dps[0]
      selectDelayProfile(def)
    }
    if (autoCfg) {
      automationCfg.value = autoCfg
      defaultSeedRatio.value = autoCfg.default_seed_ratio_limit != null ? String(autoCfg.default_seed_ratio_limit) : ''
      defaultSeedTimeMins.value = autoCfg.default_seed_time_limit_mins != null ? String(autoCfg.default_seed_time_limit_mins) : ''
      warnOnCopyFallback.value = autoCfg.warn_on_copy_fallback
      malwareBlockerEnabled.value = autoCfg.malware_blocker_enabled
      blockedExtensions.value = [...autoCfg.blocked_extensions]
      blockNoVideoTorrents.value = autoCfg.block_no_video_torrents
      stalledCleanupEnabled.value = autoCfg.stalled_cleanup_enabled
      maxStalledMins.value = autoCfg.max_stalled_mins
      maxMetadataMins.value = autoCfg.max_metadata_mins
      broadcastPreAirGuard.value = autoCfg.broadcast_pre_air_guard_enabled
      crossSeedWebhookUrl.value = autoCfg.cross_seed_webhook_url ?? ''
      hasCrossSeedApiKey.value = Boolean(autoCfg.has_cross_seed_api_key)
      clearCrossSeedApiKey.value = false
      protocolPreference.value =
        autoCfg.protocol_preference === 'usenet_first' || autoCfg.protocol_preference === 'torrent_first'
          ? autoCfg.protocol_preference
          : 'score_only'
    }
    // Kick off live client health check in background so status pills populate automatically
    if (c.some((cl) => cl.enabled)) {
      refreshQueue().catch(() => null)
    }
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load download clients'
  }
}

async function syncClientsFromProwlarr() {
  syncingProwlarr.value = true
  error.value = null
  notice.value = null
  syncWarnings.value = []
  try {
    const res = await apiFetch<{ summary: string; warnings: string[] }>(
      '/api/v1/indexers/prowlarr/sync',
      {
        method: 'POST',
        body: JSON.stringify({
          sync_indexers: false,
          sync_download_clients: true,
        }),
      },
    )
    syncWarnings.value = res.warnings
    notice.value = `Prowlarr sync complete — ${res.summary}`
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to sync from Prowlarr'
  } finally {
    syncingProwlarr.value = false
  }
}

async function refreshQueue() {
  loadingQueue.value = true
  error.value = null
  try {
    queue.value = await apiFetch<QueueResponse>('/api/v1/downloads/queue')
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to fetch queue'
  } finally {
    loadingQueue.value = false
  }
}

onMounted(() => {
  loadAll()
  window.addEventListener('keydown', onKeydown)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown)
})

async function testFormClient() {
  testing.value = true
  modalError.value = null
  modalNotice.value = null
  try {
    const effectiveUsername = showUsernameField.value ? username.value.trim() : ''
    const payload = {
      ...(editingClientId.value ? { id: editingClientId.value } : {}),
      client_type: clientType.value,
      base_url: baseUrl.value,
      username: effectiveUsername,
      secret: isBlackholeClient.value ? null : clearSecret.value ? '' : secret.value || null,
      ignore_tls_errors: ignoreTls.value,
      seed_relocate_path: seedRelocatePath.value.trim() || null,
    }
    const res = await apiFetch<{ message: string }>('/api/v1/downloads/clients/test', {
      method: 'POST',
      body: JSON.stringify(payload),
    })
    modalNotice.value = res.message
  } catch (err) {
    modalError.value = err instanceof ApiError ? err.displayMessage() : 'Connection test failed'
  } finally {
    testing.value = false
  }
}

async function saveClient() {
  saving.value = true
  modalError.value = null
  modalNotice.value = null
  error.value = null
  notice.value = null
  try {
    const isEdit = Boolean(editingClientId.value)
    const url = isEdit
      ? `/api/v1/downloads/clients/${encodeURIComponent(editingClientId.value!)}`
      : '/api/v1/downloads/clients'
    await apiFetch(url, {
      method: isEdit ? 'PUT' : 'POST',
      body: JSON.stringify({
        name: name.value,
        client_type: clientType.value,
        base_url: baseUrl.value,
        username: showUsernameField.value ? username.value.trim() || null : null,
        secret: isBlackholeClient.value ? null : clearSecret.value ? '' : secret.value || null,
        category_movies: catMovies.value,
        category_tv: catTv.value,
        category_anime: catAnime.value,
        tags: tagsText.value
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean),
        priority: Number(priority.value) || 1,
        enabled: enabled.value,
        remove_completed: removeCompleted.value,
        remove_failed: removeFailed.value,
        add_paused: addPaused.value,
        ignore_tls_errors: ignoreTls.value,
        seed_relocate_path: seedRelocatePath.value.trim() || null,
      }),
    })
    closeClientModal()
    secret.value = ''
    notice.value = isEdit
      ? 'Download client updated.'
      : 'Download client saved (credentials encrypted at rest).'
    await loadAll()
  } catch (err) {
    modalError.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save client'
  } finally {
    saving.value = false
  }
}

async function testExisting(id: string) {
  error.value = null
  notice.value = null
  testingClientId.value = id
  try {
    const res = await apiFetch<{ message: string }>('/api/v1/downloads/clients/test', {
      method: 'POST',
      body: JSON.stringify({ id }),
    })
    clientStatusOverrides.value = {
      ...clientStatusOverrides.value,
      [id]: { ok: true, error: null },
    }
    notice.value = res.message
  } catch (err) {
    const msg = err instanceof ApiError ? err.displayMessage() : 'Connection test failed'
    clientStatusOverrides.value = {
      ...clientStatusOverrides.value,
      [id]: { ok: false, error: msg },
    }
    error.value = msg
  } finally {
    testingClientId.value = null
  }
}

async function removeClient(id: string) {
  error.value = null
  try {
    await apiFetch(`/api/v1/downloads/clients/${id}`, { method: 'DELETE' })
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete client'
  }
}

async function addMapping() {
  error.value = null
  try {
    await apiFetch('/api/v1/downloads/mappings', {
      method: 'POST',
      body: JSON.stringify({
        host: mapHost.value,
        remote_path: mapRemote.value,
        local_path: mapLocal.value,
      }),
    })
    notice.value = 'Remote path mapping added.'
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add mapping'
  }
}

async function removeMapping(id: string) {
  error.value = null
  try {
    await apiFetch(`/api/v1/downloads/mappings/${id}`, { method: 'DELETE' })
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove mapping'
  }
}

async function removeQueue(item: QueueItem, blocklistItem: boolean) {
  error.value = null
  const params = new URLSearchParams({
    delete_files: deleteQueueFiles.value ? 'true' : 'false',
    blocklist: blocklistItem ? 'true' : 'false',
    release_title: item.title,
    reason: item.error_message || 'manual_blocklist',
  })
  try {
    await apiFetch(
      `/api/v1/downloads/queue/${encodeURIComponent(item.client_id)}/${encodeURIComponent(item.external_id)}?${params}`,
      { method: 'DELETE' },
    )
    notice.value = blocklistItem ? 'Removed & added to blocklist.' : 'Removed from client.'
    await Promise.all([refreshQueue(), loadAll()])
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove queue item'
  }
}

async function removeBlocklistEntry(id: string) {
  error.value = null
  try {
    await apiFetch(`/api/v1/downloads/blocklist/${id}`, { method: 'DELETE' })
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove blocklist entry'
  }
}

function addBlockedExtension() {
  let ext = newBlockedExt.value.trim().toLowerCase()
  if (!ext) return
  if (!ext.startsWith('.')) ext = `.${ext}`
  if (ext.length > 1 && !blockedExtensions.value.includes(ext)) {
    blockedExtensions.value.push(ext)
  }
  newBlockedExt.value = ''
}

function removeBlockedExtension(ext: string) {
  blockedExtensions.value = blockedExtensions.value.filter((e) => e !== ext)
}

async function saveSeedingDefaults() {
  if (!automationCfg.value) return
  savingSeeding.value = true
  error.value = null
  notice.value = null
  try {
    const ratioNum = defaultSeedRatio.value.trim() === '' ? null : Number(defaultSeedRatio.value)
    const timeNum = defaultSeedTimeMins.value.trim() === '' ? null : Number.parseInt(defaultSeedTimeMins.value, 10)
    const updated = await apiFetch<AutomationConfig>('/api/v1/settings/automation', {
      method: 'PUT',
      body: JSON.stringify({
        ...automationCfg.value,
        default_seed_ratio_limit: ratioNum !== null && Number.isFinite(ratioNum) ? ratioNum : null,
        default_seed_time_limit_mins: timeNum !== null && Number.isFinite(timeNum) ? timeNum : null,
        warn_on_copy_fallback: warnOnCopyFallback.value,
        malware_blocker_enabled: malwareBlockerEnabled.value,
        blocked_extensions: blockedExtensions.value,
        block_no_video_torrents: blockNoVideoTorrents.value,
        stalled_cleanup_enabled: stalledCleanupEnabled.value,
        max_stalled_mins: Number(maxStalledMins.value) || 120,
        max_metadata_mins: Number(maxMetadataMins.value) || 20,
        protocol_preference: protocolPreference.value,
        broadcast_pre_air_guard_enabled: broadcastPreAirGuard.value,
        cross_seed_webhook_url: crossSeedWebhookUrl.value.trim() || null,
        cross_seed_api_key: clearCrossSeedApiKey.value
          ? ''
          : crossSeedApiKey.value.trim()
            ? crossSeedApiKey.value.trim()
            : null,
      }),
    })
    automationCfg.value = updated
    blockedExtensions.value = [...updated.blocked_extensions]
    hasCrossSeedApiKey.value = Boolean(updated.has_cross_seed_api_key)
    crossSeedApiKey.value = ''
    clearCrossSeedApiKey.value = false
    notice.value = 'Torrent, seeding, hygiene & cross-seed settings saved.'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save seeding settings'
  } finally {
    savingSeeding.value = false
  }
}

function formatSize(bytes: number): string {
  if (!bytes || bytes <= 0) return '—'
  const gb = bytes / (1024 * 1024 * 1024)
  if (gb >= 1) return `${gb.toFixed(2)} GB`
  return `${(bytes / (1024 * 1024)).toFixed(0)} MB`
}

function formatSpeed(bps: number): string {
  if (!bps || bps <= 0) return '—'
  const mb = bps / (1024 * 1024)
  if (mb >= 1) return `${mb.toFixed(1)} MB/s`
  return `${(bps / 1024).toFixed(0)} KB/s`
}
</script>

<template>
  <div class="space-y-6">
    <PageTabs
      :model-value="activeTab"
      :tabs="downloadClientTabs"
      aria-label="Download client sections"
      @update:model-value="selectTab"
    />

    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-sm text-emerald-400"
    >
      {{ notice }}
    </div>

    <!-- TAB 1: CLIENTS -->
    <div v-if="activeTab === 'clients'" class="space-y-4">
      <div class="flex flex-wrap items-center justify-end gap-2">
        <Button
          v-if="prowlarrConfigured"
          size="sm"
          variant="outline"
          :disabled="syncingProwlarr"
          @click="syncClientsFromProwlarr"
        >
          <RefreshCw class="mr-1.5 size-3.5" :class="{ 'animate-spin': syncingProwlarr }" />
          {{ syncingProwlarr ? 'Syncing…' : 'Sync from Prowlarr' }}
        </Button>
        <RouterLink v-else to="/settings/integrations">
          <Button size="sm" variant="outline">
            <RefreshCw class="mr-1.5 size-3.5" />
            Configure Prowlarr Sync
          </Button>
        </RouterLink>
        <Button size="sm" @click="openAddModal">
          <Plus class="mr-1.5 size-4" />
          Add Download Client
        </Button>
      </div>

      <div
        v-if="syncWarnings.length > 0"
        class="space-y-1 rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-300"
      >
        <p v-for="(w, idx) in syncWarnings" :key="idx">• {{ w }}</p>
      </div>

      <div
        v-if="clients.length === 0"
        class="rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground"
      >
        No download clients configured yet. Add qBittorrent, Transmission, Deluge, SABnzbd, or NZBGet to start grabbing releases.
      </div>

      <div v-else class="space-y-3">
        <Card v-for="c in clients" :key="c.id" :class="!c.enabled ? 'opacity-65' : ''">
          <CardContent class="flex flex-wrap items-center justify-between gap-3 py-4">
            <div class="min-w-0 flex-1 space-y-1">
              <div class="flex flex-wrap items-center gap-2 font-medium">
                <span class="truncate">{{ c.name }}</span>
                <Badge
                  variant="outline"
                  class="gap-1.5 text-[10px]"
                  :class="{
                    'border-emerald-500/40 bg-emerald-500/10 text-emerald-400': getClientStatus(c).state === 'ok',
                    'border-destructive/40 bg-destructive/10 text-destructive': getClientStatus(c).state === 'error',
                    'text-muted-foreground': getClientStatus(c).state === 'disabled' || getClientStatus(c).state === 'checking' || getClientStatus(c).state === 'unknown',
                  }"
                >
                  <span
                    class="size-1.5 rounded-full"
                    :class="{
                      'bg-emerald-400': getClientStatus(c).state === 'ok',
                      'bg-destructive': getClientStatus(c).state === 'error',
                      'bg-muted-foreground/60': getClientStatus(c).state !== 'ok' && getClientStatus(c).state !== 'error',
                    }"
                  />
                  {{ getClientStatus(c).label }}
                </Badge>
                <Badge variant="outline" class="uppercase text-[10px]">{{ c.client_type }}</Badge>
                <Badge variant="secondary" class="uppercase text-[10px]">{{ c.protocol }}</Badge>
                <Badge v-if="c.remove_completed === false" variant="outline" class="text-[10px] text-amber-400">
                  Keep Completed
                </Badge>
                <Badge v-if="c.remove_failed === false" variant="outline" class="text-[10px] text-amber-400">
                  Keep Failed
                </Badge>
                <span class="text-xs text-muted-foreground">Priority {{ c.priority }}</span>
              </div>
              <div class="font-mono text-xs text-muted-foreground break-all">{{ c.base_url }}</div>
              <div class="text-xs text-muted-foreground">
                Categories: {{ c.category_movies }} / {{ c.category_tv }} / {{ c.category_anime }}
                <span v-if="c.seed_relocate_path" class="ml-1 font-mono text-foreground">
                  · Relocate → {{ c.seed_relocate_path }}
                </span>
              </div>
              <div v-if="c.tags && c.tags.length > 0" class="flex flex-wrap gap-1 pt-0.5">
                <Badge v-for="tag in c.tags" :key="tag" variant="outline" class="text-[10px]">
                  #{{ tag }}
                </Badge>
              </div>
              <div v-if="getClientStatus(c).error" class="text-xs break-all text-destructive">
                {{ getClientStatus(c).error }}
              </div>
            </div>
            <div class="flex shrink-0 items-center gap-1.5">
              <Button
                size="sm"
                variant="outline"
                :disabled="testingClientId === c.id"
                @click="testExisting(c.id)"
              >
                {{ testingClientId === c.id ? 'Testing…' : 'Test' }}
              </Button>
              <Button size="sm" variant="outline" @click="openEditModal(c)">
                <Pencil class="size-3.5" />
                Edit
              </Button>
              <Button
                size="icon"
                variant="ghost"
                :aria-label="`Delete client ${c.name}`"
                @click="removeClient(c.id)"
              >
                <Trash2 class="size-4 text-muted-foreground" />
              </Button>
            </div>
          </CardContent>
        </Card>
      </div>
    </div>

    <!-- Add / Edit Download Client Modal -->
    <div
      v-if="showClientModal"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4 backdrop-blur-xs"
      @click.self="closeClientModal"
    >
      <Card class="max-h-[90dvh] w-full max-w-2xl overflow-y-auto shadow-2xl">
        <CardHeader class="flex-row items-start justify-between gap-3 space-y-0">
          <div>
            <CardTitle class="text-base">
              {{ editingClientId ? 'Edit Download Client' : 'Add Download Client' }}
            </CardTitle>
            <CardDescription>
              {{
                editingClientId
                  ? 'Update client connection, credentials, or priority.'
                  : 'Choose a Torrent or Usenet download client. Credentials are encrypted at rest.'
              }}
            </CardDescription>
          </div>
          <Button size="icon" variant="ghost" class="size-8" aria-label="Close modal" @click="closeClientModal">
            <X class="size-4" />
          </Button>
        </CardHeader>
        <CardContent class="space-y-4">
          <div
            v-if="modalError"
            class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive"
          >
            {{ modalError }}
          </div>
          <div
            v-if="modalNotice"
            class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-400"
          >
            {{ modalNotice }}
          </div>

          <!-- Grouped Client Type Picker (Add) / Locked Badge (Edit) -->
          <div v-if="!editingClientId" class="space-y-3 rounded-lg border bg-muted/20 p-3">
            <div class="space-y-1.5">
              <div class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                Torrents
              </div>
              <div class="flex flex-wrap gap-1.5">
                <Button
                  v-for="kind in torrentClientKinds"
                  :key="kind"
                  type="button"
                  size="sm"
                  :variant="clientType === kind ? 'default' : 'outline'"
                  @click="selectPreset(kind)"
                >
                  {{ presets[kind].label }}
                </Button>
              </div>
            </div>
            <div class="space-y-1.5 border-t pt-2.5">
              <div class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                Usenet
              </div>
              <div class="flex flex-wrap gap-1.5">
                <Button
                  v-for="kind in usenetClientKinds"
                  :key="kind"
                  type="button"
                  size="sm"
                  :variant="clientType === kind ? 'default' : 'outline'"
                  @click="selectPreset(kind)"
                >
                  {{ presets[kind].label }}
                </Button>
              </div>
            </div>
          </div>
          <div v-else class="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
            <span>Client Type:</span>
            <Badge variant="secondary" class="text-xs">
              {{ activePreset.label }} · {{ activePreset.protocol }}
            </Badge>
            <span class="text-[11px]">(locked after creation)</span>
          </div>

          <!-- ALWAYS VISIBLE: Core Connection, Auth & Priority -->
          <div class="space-y-4">
            <div class="grid gap-4 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label>Name</Label>
                <Input v-model="name" class="text-base sm:text-sm" />
              </div>
              <div class="space-y-1.5">
                <Label>{{ isBlackholeClient ? 'Watch Folder' : 'Base URL' }}</Label>
                <Input
                  v-model="baseUrl"
                  class="font-mono text-base sm:text-sm"
                  :placeholder="activePreset.defaultUrl"
                />
              </div>
            </div>

            <!-- Blackhole Completed Folder (always visible for Blackhole) -->
            <div v-if="isBlackholeClient" class="space-y-1.5">
              <Label>Completed Downloads Folder (Optional)</Label>
              <Input
                v-model="seedRelocatePath"
                class="font-mono text-base sm:text-sm"
                :placeholder="
                  clientType === 'torrent_blackhole'
                    ? '/downloads/completed/torrents'
                    : '/downloads/completed/usenet'
                "
              />
              <p class="text-[11px] text-muted-foreground">
                Marquee drops {{ clientType === 'torrent_blackhole' ? '.torrent / .magnet' : '.nzb' }} files into the Watch Folder and scans this folder for finished downloads to import.
              </p>
            </div>

            <!-- qBittorrent Auth Mode Toggle -->
            <div
              v-if="clientType === 'qbittorrent'"
              class="flex flex-wrap items-center justify-between gap-2 rounded-lg border bg-muted/20 px-3 py-2.5"
            >
              <div class="min-w-0">
                <div class="text-xs font-medium">Authentication Method</div>
                <div class="text-[11px] text-muted-foreground">
                  {{
                    qbitAuthMode === 'api_key'
                      ? 'qBittorrent v5.2+ WebUI API key (stateless Bearer header — no login cookie).'
                      : 'Classic qBittorrent WebUI username & password login.'
                  }}
                </div>
              </div>
              <div class="inline-flex rounded-md border bg-background p-0.5 text-xs">
                <button
                  type="button"
                  class="rounded px-2.5 py-1 font-medium transition-colors cursor-pointer"
                  :class="
                    qbitAuthMode === 'api_key'
                      ? 'bg-primary text-primary-foreground'
                      : 'text-muted-foreground hover:text-foreground'
                  "
                  @click="setQbitAuthMode('api_key')"
                >
                  API Key
                </button>
                <button
                  type="button"
                  class="rounded px-2.5 py-1 font-medium transition-colors cursor-pointer"
                  :class="
                    qbitAuthMode === 'login'
                      ? 'bg-primary text-primary-foreground'
                      : 'text-muted-foreground hover:text-foreground'
                  "
                  @click="setQbitAuthMode('login')"
                >
                  Username &amp; Password
                </button>
              </div>
            </div>

            <!-- Credentials Row (hidden for Blackhole) -->
            <div v-if="activePreset.needsSecret" class="grid gap-4 sm:grid-cols-2">
              <div v-if="showUsernameField" class="space-y-1.5">
                <Label>Username</Label>
                <Input v-model="username" class="text-base sm:text-sm" />
              </div>
              <div class="space-y-1.5" :class="{ 'sm:col-span-2': !showUsernameField }">
                <Label>{{ activeSecretLabel }}</Label>
                <div class="flex items-center gap-2">
                  <Input
                    v-model="secret"
                    type="password"
                    class="text-base sm:text-sm"
                    :placeholder="
                      clearSecret
                        ? 'Will be cleared on save'
                        : editingClientId && editingHasSecret
                          ? 'Leave blank to keep existing secret'
                          : clientType === 'qbittorrent' && qbitAuthMode === 'api_key'
                            ? 'qbt_... (encrypted at rest)'
                            : 'Encrypted at rest'
                    "
                    @input="clearSecret = false"
                  />
                  <Button
                    v-if="editingClientId && editingHasSecret"
                    type="button"
                    size="sm"
                    :variant="clearSecret ? 'destructive' : 'outline'"
                    class="shrink-0"
                    @click="
                      clearSecret = !clearSecret;
                      if (clearSecret) secret = ''
                    "
                  >
                    {{ clearSecret ? 'Undo Clear' : 'Clear' }}
                  </Button>
                </div>
              </div>
            </div>

            <!-- Priority + Enabled (Always Visible Essentials) -->
            <div class="grid gap-4 sm:grid-cols-2 items-end">
              <div class="space-y-1.5">
                <Label>Priority (1 = highest)</Label>
                <Input v-model.number="priority" type="number" min="1" max="50" class="text-base sm:text-sm" />
              </div>
              <label class="flex cursor-pointer items-center justify-between gap-2 rounded-md border px-3 py-2 text-sm">
                <span class="font-medium text-xs">Client Enabled</span>
                <input v-model="enabled" type="checkbox" class="size-4 accent-primary" />
              </label>
            </div>
          </div>

          <!-- EXPANDABLE BOX 1: Categories & Tags -->
          <div class="rounded-lg border bg-muted/15 overflow-hidden">
            <button
              type="button"
              class="flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left hover:bg-muted/40 transition-colors cursor-pointer"
              @click="categoriesExpanded = !categoriesExpanded"
            >
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="text-xs font-semibold">Categories &amp; Tags</span>
                  <Badge variant="outline" class="font-mono text-[10px] font-normal">
                    {{ categoriesSummary }}
                  </Badge>
                  <Badge v-if="parsedTagsCount > 0" variant="secondary" class="text-[10px]">
                    {{ parsedTagsCount }} {{ parsedTagsCount === 1 ? 'tag' : 'tags' }}
                  </Badge>
                </div>
                <p class="mt-0.5 text-[11px] text-muted-foreground">
                  Media-type categories and optional grab tags/labels.
                </p>
              </div>
              <ChevronDown v-if="categoriesExpanded" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>

            <div v-if="categoriesExpanded" class="space-y-4 border-t p-3.5">
              <div class="grid gap-3 sm:grid-cols-3">
                <div class="space-y-1.5">
                  <Label class="text-xs">Movies Category</Label>
                  <Input v-model="catMovies" class="font-mono text-base sm:text-xs" />
                </div>
                <div class="space-y-1.5">
                  <Label class="text-xs">TV Category</Label>
                  <Input v-model="catTv" class="font-mono text-base sm:text-xs" />
                </div>
                <div class="space-y-1.5">
                  <Label class="text-xs">Anime Category</Label>
                  <Input v-model="catAnime" class="font-mono text-base sm:text-xs" />
                </div>
              </div>

              <div class="space-y-1.5 border-t pt-3">
                <Label class="text-xs">Tags (Optional, comma-separated)</Label>
                <Input
                  v-model="tagsText"
                  class="text-base sm:text-sm"
                  placeholder="e.g. marquee, 4k, private"
                />
                <p class="text-[11px] text-muted-foreground">
                  <template v-if="clientType === 'qbittorrent'">
                    Applied as qBittorrent torrent tags on every grab alongside the media category.
                  </template>
                  <template v-else-if="clientType === 'transmission'">
                    Applied as Transmission torrent labels alongside the media category.
                  </template>
                  <template v-else>
                    Stored for reference &amp; Prowlarr sync ({{ activePreset.label }} only supports a single category per download).
                  </template>
                </p>
              </div>
            </div>
          </div>

          <!-- EXPANDABLE BOX 2: Behavior & Advanced -->
          <div class="rounded-lg border bg-muted/15 overflow-hidden">
            <button
              type="button"
              class="flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left hover:bg-muted/40 transition-colors cursor-pointer"
              @click="advancedExpanded = !advancedExpanded"
            >
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="text-xs font-semibold">Behavior &amp; Advanced</span>
                  <Badge variant="outline" class="text-[10px] font-normal">
                    {{ advancedSummary }}
                  </Badge>
                </div>
                <p class="mt-0.5 text-[11px] text-muted-foreground">
                  Cleanup rules{{ isBlackholeClient ? '.' : ', paused grabs, self-signed TLS' }}{{ activePreset.supportsRelocate ? ', and seed relocation.' : isBlackholeClient ? '' : '.' }}
                </p>
              </div>
              <ChevronDown v-if="advancedExpanded" class="size-4 shrink-0 text-muted-foreground" />
              <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
            </button>

            <div v-if="advancedExpanded" class="space-y-4 border-t p-3.5">
              <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2 text-sm">
                <label class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2">
                  <input v-model="removeCompleted" type="checkbox" class="size-4 accent-primary" />
                  <span class="text-xs">Auto-remove completed (after import/seed)</span>
                </label>
                <label class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2">
                  <input v-model="removeFailed" type="checkbox" class="size-4 accent-primary" />
                  <span class="text-xs">Auto-remove failed downloads</span>
                </label>
                <label
                  v-if="!isBlackholeClient"
                  class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2"
                >
                  <input v-model="addPaused" type="checkbox" class="size-4 accent-primary" />
                  <span class="text-xs">Add downloads paused</span>
                </label>
                <label
                  v-if="!isBlackholeClient"
                  class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2"
                >
                  <input v-model="ignoreTls" type="checkbox" class="size-4 accent-primary" />
                  <span class="text-xs">Allow self-signed HTTPS certificate</span>
                </label>
              </div>

              <div v-if="activePreset.supportsRelocate" class="space-y-1.5 border-t pt-3">
                <Label class="text-xs">Seed Relocation Path (Optional — Cache → Array)</Label>
                <Input
                  v-model="seedRelocatePath"
                  class="font-mono text-base sm:text-sm"
                  placeholder="e.g. /data/torrents-seed (leave empty to import in-place)"
                />
                <p class="text-[11px] text-muted-foreground">
                  When set, Marquee asks the client to relocate completed torrents here before hardlinking into your library.
                </p>
              </div>
            </div>
          </div>

          <div class="flex flex-wrap items-center justify-between gap-2 border-t pt-4">
            <Button size="sm" variant="outline" :disabled="testing" @click="testFormClient">
              {{ testing ? 'Testing…' : 'Test Connection' }}
            </Button>
            <div class="flex items-center gap-2">
              <Button size="sm" variant="ghost" @click="closeClientModal">Cancel</Button>
              <Button size="sm" :disabled="saving" @click="saveClient">
                {{ saving ? 'Saving…' : editingClientId ? 'Save Changes' : 'Save Client' }}
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>
    </div>

    <!-- TAB 1.5: TORRENT & SEEDING DEFAULTS -->
    <div v-if="activeTab === 'seeding'" class="space-y-4">
      <Card>
        <CardHeader>
          <CardTitle class="text-base">Global Torrent &amp; Seeding Defaults</CardTitle>
          <CardDescription>
            Fallback seed ratio and seed time goals pushed to torrent clients when an indexer does not define its own override.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="grid gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label>Default Seed Ratio Limit</Label>
              <Input
                v-model="defaultSeedRatio"
                type="number"
                step="0.1"
                min="0"
                placeholder="Leave blank to use client default (e.g. 1.0 or 2.0)"
              />
            </div>
            <div class="space-y-1.5">
              <Label>Default Seed Time Limit (minutes)</Label>
              <Input
                v-model="defaultSeedTimeMins"
                type="number"
                min="0"
                placeholder="Leave blank to use client default (e.g. 10080 = 7 days)"
              />
            </div>
          </div>

          <label class="flex cursor-pointer items-center gap-2 text-sm">
            <input v-model="warnOnCopyFallback" type="checkbox" class="accent-primary" />
            Warn when torrent hardlink falls back to copy (cross-filesystem mount detected)
          </label>

          <div class="flex justify-end">
            <Button size="sm" :disabled="savingSeeding || !automationCfg" @click="saveSeedingDefaults">
              {{ savingSeeding ? 'Saving…' : 'Save Seeding & Hygiene Settings' }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle class="text-base">Queue Hygiene, Malware Blocker &amp; Protocol Preference</CardTitle>
          <CardDescription>
            Block fake/malware releases mid-download (torrents) and prior to import (torrents &amp; Usenet), protect against stalled grabs, and set hybrid Usenet/Torrent preference.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4 text-xs">
          <div class="space-y-2.5">
            <label class="flex cursor-pointer items-center gap-2 text-sm">
              <input v-model="malwareBlockerEnabled" type="checkbox" class="accent-primary" />
              Enable mid-download &amp; pre-import malware/extension blocker
            </label>
            <label class="flex cursor-pointer items-center gap-2 text-sm">
              <input v-model="blockNoVideoTorrents" type="checkbox" class="accent-primary" />
              Block downloads (torrents &amp; Usenet) containing no video or archive files (.rar/.zip/.7z are preserved safely)
            </label>
          </div>

          <div class="space-y-2">
            <Label>Blocked File Extensions</Label>
            <div class="flex flex-wrap gap-1.5">
              <span
                v-for="ext in blockedExtensions"
                :key="ext"
                class="inline-flex items-center gap-1 rounded-md border bg-muted/50 px-2 py-0.5 font-mono text-[11px]"
              >
                {{ ext }}
                <button
                  type="button"
                  class="cursor-pointer text-muted-foreground hover:text-destructive"
                  @click="removeBlockedExtension(ext)"
                >
                  <X class="size-3" />
                </button>
              </span>
            </div>
            <div class="flex max-w-xs gap-2">
              <Input
                v-model="newBlockedExt"
                placeholder=".lnk or .exe"
                class="h-9 sm:h-8 font-mono text-base sm:text-xs"
                @keyup.enter.prevent="addBlockedExtension"
              />
              <Button size="sm" variant="outline" class="h-8" @click="addBlockedExtension">Add</Button>
            </div>
          </div>

          <div class="grid gap-4 border-t pt-4 sm:grid-cols-3">
            <div class="space-y-2">
              <label class="flex cursor-pointer items-center gap-2 font-medium">
                <input v-model="stalledCleanupEnabled" type="checkbox" class="accent-primary" />
                Auto-clean stalled torrents (Opt-in)
              </label>
              <p class="text-[11px] text-muted-foreground">
                Applies to torrent clients only (qBittorrent, Transmission, Deluge). Indexers with "Skip stalled strikes" enabled are never penalized.
              </p>
            </div>
            <div class="space-y-1.5">
              <Label>Max Stalled Time (minutes)</Label>
              <Input v-model.number="maxStalledMins" type="number" min="5" max="10080" class="h-9 sm:h-8 text-base sm:text-xs" />
            </div>
            <div class="space-y-1.5">
              <Label>Max Metadata Wait (minutes)</Label>
              <Input v-model.number="maxMetadataMins" type="number" min="1" max="1440" class="h-9 sm:h-8 text-base sm:text-xs" />
            </div>
          </div>

          <div class="grid gap-4 border-t pt-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label>Hybrid Protocol Preference</Label>
              <select
                v-model="protocolPreference"
                class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-xs"
              >
                <option value="score_only">Score Only (quality &amp; CF score decides)</option>
                <option value="usenet_first">Prefer Usenet (tie-break toward Usenet)</option>
                <option value="torrent_first">Prefer Torrent (tie-break toward Torrent)</option>
              </select>
            </div>
            <div class="flex items-end justify-end">
              <Button size="sm" :disabled="savingSeeding || !automationCfg" @click="saveSeedingDefaults">
                {{ savingSeeding ? 'Saving…' : 'Save Seeding & Hygiene Settings' }}
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle class="text-base">Cache → Array Seed Relocation</CardTitle>
          <CardDescription>
            Configure a per-client Seed Relocation Path by editing any torrent client on the Clients tab.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-2 text-xs">
          <div
            v-for="c in clients.filter((cl) => cl.protocol === 'torrent')"
            :key="c.id"
            class="flex items-center justify-between rounded border px-3 py-2"
          >
            <div>
              <span class="font-medium">{{ c.name }}</span>
              <span class="ml-2 font-mono text-muted-foreground">
                {{ c.seed_relocate_path || 'Disabled (import in-place)' }}
              </span>
            </div>
            <Button size="sm" variant="outline" @click="openEditModal(c)">Edit</Button>
          </div>
          <p
            v-if="clients.filter((cl) => cl.protocol === 'torrent').length === 0"
            class="text-muted-foreground"
          >
            No torrent download clients configured yet.
          </p>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle class="text-base">Cross-Seed Webhook (Optional)</CardTitle>
          <CardDescription>
            Notify an external cross-seed instance with <code>infoHash</code> and <code>path</code> immediately after a torrent import succeeds.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label>Webhook URL</Label>
              <Input
                v-model="crossSeedWebhookUrl"
                class="text-base sm:text-sm"
                placeholder="http://cross-seed:2468/api/webhook"
              />
            </div>
            <div class="space-y-1.5">
              <Label>API Key (Optional)</Label>
              <div class="flex items-center gap-2">
                <Input
                  v-model="crossSeedApiKey"
                  type="password"
                  class="text-base sm:text-sm"
                  :placeholder="
                    clearCrossSeedApiKey
                      ? 'Will be cleared on save'
                      : hasCrossSeedApiKey
                        ? 'Encrypted key saved (leave blank to keep)'
                        : 'Sent via X-Api-Key header'
                  "
                  @input="clearCrossSeedApiKey = false"
                />
                <Button
                  v-if="hasCrossSeedApiKey && !clearCrossSeedApiKey"
                  type="button"
                  size="sm"
                  variant="outline"
                  class="shrink-0"
                  @click="clearCrossSeedApiKey = true; crossSeedApiKey = ''"
                >
                  Clear
                </Button>
              </div>
            </div>
          </div>
          <div class="flex justify-end">
            <Button size="sm" :disabled="savingSeeding || !automationCfg" @click="saveSeedingDefaults">
              {{ savingSeeding ? 'Saving…' : 'Save Cross-Seed Settings' }}
            </Button>
          </div>
        </CardContent>
      </Card>
    </div>

    <!-- TAB 1.75: DELAY PROFILES -->
    <div v-if="activeTab === 'delay'" class="space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex flex-wrap gap-1.5">
          <Button
            v-for="p in delayProfiles"
            :key="p.id"
            size="sm"
            :variant="editingDelayId === p.id ? 'default' : 'outline'"
            @click="selectDelayProfile(p)"
          >
            {{ p.name }}
            <Badge v-if="p.is_default" variant="secondary" class="ml-1.5 text-[10px]">Default</Badge>
            <Badge v-if="!p.enabled" variant="outline" class="ml-1.5 text-[10px] text-muted-foreground">Disabled</Badge>
          </Button>
        </div>
        <Button size="sm" variant="outline" @click="startNewDelayProfile">
          <Plus class="mr-1.5 size-3.5" />
          New Tag Profile
        </Button>
      </div>

      <Card>
        <CardHeader class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="text-base">
              {{ editingDelayId ? `Edit Delay Profile: ${dpName}` : 'Create Tag-Scoped Delay Profile' }}
            </CardTitle>
            <CardDescription>
              Applied automatically during RSS Sync. Manual interactive and automatic searches always grab immediately.
            </CardDescription>
          </div>
          <div class="flex shrink-0 items-center gap-2">
            <Button
              v-if="editingDelayId && !editingDelayIsDefault"
              size="sm"
              variant="outline"
              class="text-destructive"
              @click="deleteDelayProfile(delayProfiles.find((d) => d.id === editingDelayId)!)"
            >
              <Trash2 class="mr-1.5 size-3.5" />
              Delete
            </Button>
            <Button size="sm" :disabled="savingDelay" @click="saveDelayProfile">
              {{ savingDelay ? 'Saving…' : 'Save Delay Profile' }}
            </Button>
          </div>
        </CardHeader>
        <CardContent class="space-y-5">
          <!-- Live Plain-English Summary -->
          <div class="rounded-lg border border-primary/30 bg-primary/5 p-3 text-xs text-foreground">
            <span class="font-semibold text-primary">Behavior: </span>
            {{ liveDelaySummary }}
          </div>

          <div class="grid grid-cols-1 gap-4 sm:grid-cols-3">
            <div class="space-y-1.5">
              <Label>Profile Name</Label>
              <Input v-model="dpName" class="text-base sm:text-sm" placeholder="e.g. Primetime Broadcast TV" />
            </div>
            <div v-if="!editingDelayIsDefault" class="space-y-1.5">
              <Label>Tags (comma-separated)</Label>
              <Input v-model="dpTagsText" class="text-base sm:text-sm" placeholder="e.g. broadcast, anime, 4k" />
            </div>
            <div class="space-y-1.5">
              <Label>Priority (lower = checked first)</Label>
              <Input v-model.number="dpPriority" type="number" min="1" max="100" class="text-base sm:text-sm" />
            </div>
          </div>
          <label class="flex min-h-10 cursor-pointer items-center gap-2 text-xs sm:min-h-0">
            <input v-model="dpEnabled" type="checkbox" class="size-4 accent-primary" />
            <span>Delay profile enabled (uncheck to disable delays for matching items)</span>
          </label>

          <!-- Source Priority Cards -->
          <div class="space-y-2">
            <Label>Source Priority</Label>
            <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-3">
              <button
                type="button"
                class="min-h-10 cursor-pointer rounded-lg border p-3 text-left text-xs transition-colors"
                :class="dpPreferredProtocol === 'usenet' ? 'border-primary bg-primary/10' : 'bg-card hover:bg-accent/50'"
                @click="dpPreferredProtocol = 'usenet'"
              >
                <div class="font-semibold">Prefer Paid NZB (Usenet)</div>
                <p class="mt-0.5 text-muted-foreground">Hold torrents briefly so Usenet can land first.</p>
              </button>
              <button
                type="button"
                class="min-h-10 cursor-pointer rounded-lg border p-3 text-left text-xs transition-colors"
                :class="dpPreferredProtocol === 'torrent' ? 'border-primary bg-primary/10' : 'bg-card hover:bg-accent/50'"
                @click="dpPreferredProtocol = 'torrent'"
              >
                <div class="font-semibold">Prefer Torrents</div>
                <p class="mt-0.5 text-muted-foreground">Hold Usenet briefly so private trackers can land first.</p>
              </button>
              <button
                type="button"
                class="min-h-10 cursor-pointer rounded-lg border p-3 text-left text-xs transition-colors"
                :class="dpPreferredProtocol === 'none' ? 'border-primary bg-primary/10' : 'bg-card hover:bg-accent/50'"
                @click="dpPreferredProtocol = 'none'"
              >
                <div class="font-semibold">Best Score Wins</div>
                <p class="mt-0.5 text-muted-foreground">No protocol wait; quality &amp; CF score decide.</p>
              </button>
            </div>
            <div v-if="dpPreferredProtocol !== 'none'" class="max-w-xs space-y-1.5 pt-1">
              <Label class="text-xs">Fallback Protocol Wait Window (minutes)</Label>
              <Input v-model.number="dpFallbackDelayMins" type="number" min="0" max="10080" class="text-base sm:text-sm" />
            </div>
          </div>

          <!-- Quality Patience Presets -->
          <div class="space-y-2 border-t pt-4">
            <Label>Quality Patience (Wait for Higher Quality)</Label>
            <div class="flex flex-wrap gap-1.5">
              <Button
                v-for="opt in [
                  { k: '0', label: 'Immediate (0m)' },
                  { k: '60', label: 'Short Wait (1h)' },
                  { k: '180', label: 'Balanced (3h)' },
                  { k: '360', label: 'Overnight Wait (6h)' },
                  { k: 'custom', label: 'Custom' },
                ] as const"
                :key="opt.k"
                size="sm"
                :variant="dpQualityPreset === opt.k ? 'default' : 'outline'"
                @click="applyQualityPreset(opt.k)"
              >
                {{ opt.label }}
              </Button>
            </div>
            <div v-if="dpQualityPreset === 'custom'" class="grid grid-cols-1 gap-3 pt-2 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label class="text-xs">Usenet Quality Wait (minutes)</Label>
                <Input v-model.number="dpUsenetDelayMins" type="number" min="0" max="10080" class="text-base sm:text-sm" />
              </div>
              <div class="space-y-1.5">
                <Label class="text-xs">Torrent Quality Wait (minutes)</Label>
                <Input v-model.number="dpTorrentDelayMins" type="number" min="0" max="10080" class="text-base sm:text-sm" />
              </div>
            </div>
          </div>

          <!-- Cutoff Bypass, Usenet Propagation & TVMaze Pre-Air Guard -->
          <div class="grid grid-cols-1 gap-4 border-t pt-4 sm:grid-cols-2">
            <div class="space-y-2.5">
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-xs sm:min-h-0">
                <input v-model="dpBypassHighest" type="checkbox" class="accent-primary" />
                <span>Bypass Quality Patience wait when release meets quality &amp; CF cutoff (Usenet propagation age &amp; protocol wait still apply)</span>
              </label>
              <div class="space-y-1.5">
                <Label class="text-xs">Optional CF Score Bypass Threshold</Label>
                <Input
                  v-model="dpBypassCfScore"
                  type="number"
                  class="text-base sm:text-sm"
                  placeholder="Leave blank to disable"
                />
              </div>
            </div>

            <div class="space-y-2.5">
              <div class="space-y-1.5">
                <Label class="text-xs">Minimum Usenet Propagation Age: {{ dpMinUsenetAgeMins }} min</Label>
                <input
                  v-model.number="dpMinUsenetAgeMins"
                  type="range"
                  min="0"
                  max="60"
                  step="5"
                  class="w-full accent-primary"
                />
              </div>
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-xs sm:min-h-0">
                <input v-model="broadcastPreAirGuard" type="checkbox" class="accent-primary" />
                <span>Broadcast Pre-Air Guard (TVMaze, global) — block broadcast TV before airstamp</span>
              </label>
            </div>
          </div>
        </CardContent>
      </Card>
    </div>

    <!-- TAB 2: LIVE QUEUE -->
    <div v-if="activeTab === 'queue'" class="space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex flex-wrap gap-2">
          <Badge
            v-for="ch in queue?.clients || []"
            :key="ch.client_id"
            :variant="ch.ok ? 'secondary' : 'destructive'"
          >
            {{ ch.client_name }}: {{ ch.ok ? `${ch.items_count} item(s)` : ch.error }}
          </Badge>
        </div>
        <div class="flex flex-wrap items-center gap-3">
          <label class="flex cursor-pointer items-center gap-1.5 text-xs text-muted-foreground">
            <input v-model="deleteQueueFiles" type="checkbox" class="accent-primary" />
            <span>Delete files on remove</span>
          </label>
          <Button size="sm" variant="outline" :disabled="loadingQueue" @click="refreshQueue">
            <RefreshCw class="mr-1.5 size-3.5" :class="{ 'animate-spin': loadingQueue }" />
            Refresh
          </Button>
        </div>
      </div>

      <div
        v-if="!queue || queue.items.length === 0"
        class="rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground"
      >
        Queue is empty across all enabled download clients.
      </div>

      <div v-else class="overflow-x-auto rounded-md border">
        <table class="w-full text-left text-xs">
          <thead class="border-b bg-muted/40 text-muted-foreground">
            <tr>
              <th class="px-3 py-2">Status</th>
              <th class="px-3 py-2">Title & Output Path</th>
              <th class="px-3 py-2">Client</th>
              <th class="px-3 py-2">Progress</th>
              <th class="px-3 py-2">Size</th>
              <th class="px-3 py-2">Speed</th>
              <th class="px-3 py-2">Actions</th>
            </tr>
          </thead>
          <tbody class="divide-y">
            <tr v-for="item in queue.items" :key="`${item.client_id}-${item.external_id}`">
              <td class="px-3 py-2 whitespace-nowrap">
                <Badge
                  :variant="item.status === 'failed' ? 'destructive' : 'secondary'"
                  class="uppercase text-[10px]"
                >
                  {{ item.status }}
                </Badge>
              </td>
              <td class="px-3 py-2 max-w-md">
                <div class="font-medium truncate" :title="item.title">{{ item.title }}</div>
                <div v-if="item.mapped_output_path" class="font-mono text-[11px] text-muted-foreground truncate">
                  {{ item.mapped_output_path }}
                </div>
                <div v-if="item.error_message" class="text-[11px] text-destructive">
                  {{ item.error_message }}
                </div>
              </td>
              <td class="px-3 py-2 whitespace-nowrap">{{ item.client_name }}</td>
              <td class="px-3 py-2 whitespace-nowrap">{{ item.progress_pct.toFixed(1) }}%</td>
              <td class="px-3 py-2 whitespace-nowrap">{{ formatSize(item.size_bytes) }}</td>
              <td class="px-3 py-2 whitespace-nowrap">{{ formatSpeed(item.download_speed_bps) }}</td>
              <td class="px-3 py-2 whitespace-nowrap">
                <div class="flex gap-1">
                  <Button size="sm" variant="ghost" title="Remove" @click="removeQueue(item, false)">
                    <Trash2 class="size-3.5" />
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    title="Remove & Blocklist"
                    @click="removeQueue(item, true)"
                  >
                    <Ban class="size-3.5 text-destructive" />
                  </Button>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>

    <!-- TAB 3: REMOTE PATH MAPPINGS & BLOCKLIST -->
    <div v-if="activeTab === 'mappings'" class="space-y-6">
      <Card>
        <CardHeader>
          <CardTitle class="text-base">Remote Path Mappings (Docker / Unraid)</CardTitle>
          <CardDescription>
            Translate paths reported by your download client (e.g. <code>/downloads</code>) into the path Marquee sees inside its container (e.g. <code>/data/downloads</code>).
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="grid gap-3 sm:grid-cols-3">
            <div class="space-y-1.5">
              <Label>Client Host (or * for all)</Label>
              <Input v-model="mapHost" placeholder="* or download-client-host" />
            </div>
            <div class="space-y-1.5">
              <Label>Remote Path (Client sees)</Label>
              <Input v-model="mapRemote" placeholder="/downloads" />
            </div>
            <div class="space-y-1.5">
              <Label>Local Path (Marquee sees)</Label>
              <Input v-model="mapLocal" placeholder="/data/downloads" />
            </div>
          </div>
          <Button size="sm" @click="addMapping">
            <Plus class="mr-1.5 size-4" />
            Add Mapping
          </Button>

          <div v-if="mappings.length > 0" class="space-y-2 pt-2">
            <div
              v-for="m in mappings"
              :key="m.id"
              class="flex items-center justify-between rounded border px-3 py-2 text-xs font-mono"
            >
              <span>{{ m.host }}: {{ m.remote_path }} → {{ m.local_path }}</span>
              <Button size="icon" variant="ghost" @click="removeMapping(m.id)">
                <Trash2 class="size-3.5 text-muted-foreground" />
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle class="text-base">Blocklist ({{ blocklist.length }})</CardTitle>
          <CardDescription>Failed or manually rejected releases prevented from re-grabbing.</CardDescription>
        </CardHeader>
        <CardContent>
          <div v-if="blocklist.length === 0" class="text-sm text-muted-foreground">
            Blocklist is empty.
          </div>
          <div v-else class="space-y-2">
            <div
              v-for="b in blocklist"
              :key="b.id"
              class="flex items-center justify-between rounded border px-3 py-2 text-xs"
            >
              <div>
                <div class="font-mono">{{ b.release_title }}</div>
                <div class="text-muted-foreground">{{ b.protocol }} · {{ b.reason }}</div>
              </div>
              <Button size="icon" variant="ghost" @click="removeBlocklistEntry(b.id)">
                <Trash2 class="size-3.5 text-muted-foreground" />
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>
    </div>
  </div>
</template>

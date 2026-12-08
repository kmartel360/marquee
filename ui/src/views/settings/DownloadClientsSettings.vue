<script setup lang="ts">
import {
  Ban,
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
import DownloadClientFormModal from '@/components/DownloadClientFormModal.vue'
import FolderBrowser from '@/components/FolderBrowser.vue'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

const auth = useAuthStore()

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
  error.value = null
  notice.value = null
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
const testingClients = ref<Record<string, boolean>>({})
const savingMapping = ref(false)
let queueReqSeq = 0

interface ConfirmDialogState {
  title: string
  description: string
  confirmLabel: string
  onConfirm: () => Promise<void>
}
const confirmDialog = ref<ConfirmDialogState | null>(null)
const confirmBusy = ref(false)

function openConfirm(state: ConfirmDialogState) {
  confirmDialog.value = state
}

function closeConfirm() {
  if (confirmBusy.value) return
  confirmDialog.value = null
}

async function executeConfirm() {
  if (!confirmDialog.value || confirmBusy.value) return
  confirmBusy.value = true
  try {
    await confirmDialog.value.onConfirm()
    confirmDialog.value = null
  } finally {
    confirmBusy.value = false
  }
}

function onGlobalKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && confirmDialog.value && !confirmBusy.value) {
    closeConfirm()
  }
}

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
    delayProfiles.value = await apiFetch<DelayProfileItem[]>('/api/v1/settings/delay-profiles')
    selectDelayProfile(saved)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save delay profile'
  } finally {
    savingDelay.value = false
  }
}

function requestDeleteCurrentDelayProfile() {
  const target = delayProfiles.value.find((d) => d.id === editingDelayId.value)
  if (!target || target.is_default) return
  openConfirm({
    title: 'Delete Delay Profile?',
    description: `Remove delay profile "${target.name}"? Matching tagged titles will fall back to the default delay profile.`,
    confirmLabel: 'Delete Profile',
    onConfirm: () => deleteDelayProfile(target),
  })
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
    delayProfiles.value = await apiFetch<DelayProfileItem[]>('/api/v1/settings/delay-profiles')
    const def = delayProfiles.value.find((d) => d.is_default) ?? delayProfiles.value[0]
    if (def) selectDelayProfile(def)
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

// Add / Edit Client Modal (shared DownloadClientFormModal)
const showClientModal = ref(false)
const editingClient = ref<DownloadClientItem | null>(null)

// Remote Path Mapping Form
const mapHost = ref('')
const mapRemote = ref('')
const mapLocal = ref('')
const showMapLocalBrowser = ref(false)

function openAddModal() {
  editingClient.value = null
  showClientModal.value = true
}

function openEditModal(c: DownloadClientItem) {
  editingClient.value = c
  showClientModal.value = true
}

function closeClientModal() {
  showClientModal.value = false
  editingClient.value = null
}

async function onClientModalSaved(msg: string) {
  notice.value = msg
  await loadAll()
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
      refreshQueue(true).catch(() => null)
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

async function refreshQueue(silent = false) {
  const seq = ++queueReqSeq
  loadingQueue.value = true
  if (!silent) error.value = null
  try {
    const res = await apiFetch<QueueResponse>('/api/v1/downloads/queue')
    if (seq !== queueReqSeq) return
    queue.value = res
  } catch (err) {
    if (seq !== queueReqSeq) return
    if (!silent) {
      error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to fetch queue'
    }
  } finally {
    if (seq === queueReqSeq) loadingQueue.value = false
  }
}

onMounted(() => {
  loadAll()
  window.addEventListener('keydown', onGlobalKeydown)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onGlobalKeydown)
})

async function testExisting(id: string) {
  if (testingClients.value[id]) return
  error.value = null
  notice.value = null
  testingClients.value = { ...testingClients.value, [id]: true }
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
    const next = { ...testingClients.value }
    delete next[id]
    testingClients.value = next
  }
}

function requestRemoveClient(c: DownloadClientItem) {
  openConfirm({
    title: 'Delete Download Client?',
    description: `Remove "${c.name}" and its encrypted credentials? Active transfers in the external client are not deleted.`,
    confirmLabel: 'Delete Client',
    onConfirm: () => removeClient(c.id),
  })
}

async function removeClient(id: string) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/downloads/clients/${id}`, { method: 'DELETE' })
    notice.value = 'Download client deleted.'
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete client'
  }
}

async function addMapping() {
  if (savingMapping.value) return
  if (!mapHost.value.trim() || !mapRemote.value.trim() || !mapLocal.value.trim()) {
    error.value = 'Host, Remote Path, and Local Path are all required.'
    return
  }
  savingMapping.value = true
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/downloads/mappings', {
      method: 'POST',
      body: JSON.stringify({
        host: mapHost.value.trim(),
        remote_path: mapRemote.value.trim(),
        local_path: mapLocal.value.trim(),
      }),
    })
    notice.value = 'Remote path mapping added.'
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add mapping'
  } finally {
    savingMapping.value = false
  }
}

function requestRemoveMapping(m: RemoteMapping) {
  openConfirm({
    title: 'Delete Path Mapping?',
    description: `Remove mapping ${m.host}: ${m.remote_path} → ${m.local_path}?`,
    confirmLabel: 'Delete Mapping',
    onConfirm: () => removeMapping(m.id),
  })
}

async function removeMapping(id: string) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/downloads/mappings/${id}`, { method: 'DELETE' })
    notice.value = 'Remote path mapping deleted.'
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove mapping'
  }
}

function requestRemoveQueue(item: QueueItem, blocklistItem: boolean) {
  const willDeleteFiles = deleteQueueFiles.value && !auth.readOnlyMode
  const fileNote = willDeleteFiles
    ? ' Downloaded files on disk WILL also be deleted.'
    : ' Downloaded files on disk will be kept.'
  openConfirm({
    title: blocklistItem ? 'Remove & Blocklist Download?' : 'Remove Download from Client?',
    description: `${blocklistItem ? 'Remove and blocklist' : 'Remove'} "${item.title}" from ${item.client_name}?${fileNote}`,
    confirmLabel: blocklistItem ? 'Remove & Blocklist' : 'Remove',
    onConfirm: () => removeQueue(item, blocklistItem),
  })
}

async function removeQueue(item: QueueItem, blocklistItem: boolean) {
  error.value = null
  notice.value = null
  const willDeleteFiles = deleteQueueFiles.value && !auth.readOnlyMode
  const params = new URLSearchParams({
    delete_files: willDeleteFiles ? 'true' : 'false',
    blocklist: blocklistItem ? 'true' : 'false',
    release_title: item.title,
    reason: item.error_message || 'manual_blocklist',
  })
  try {
    await apiFetch(
      `/api/v1/downloads/queue/${encodeURIComponent(item.client_id)}/${encodeURIComponent(item.external_id)}?${params}`,
      { method: 'DELETE' },
    )
    deleteQueueFiles.value = false
    notice.value = blocklistItem ? 'Removed & added to blocklist.' : 'Removed from client.'
    await Promise.all([refreshQueue(), loadAll()])
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove queue item'
  }
}

function requestRemoveBlocklistEntry(b: BlocklistItem) {
  openConfirm({
    title: 'Remove Blocklist Entry?',
    description: `Remove "${b.release_title}" from the blocklist? Future searches will be allowed to grab this release again.`,
    confirmLabel: 'Remove Entry',
    onConfirm: () => removeBlocklistEntry(b.id),
  })
}

async function removeBlocklistEntry(id: string) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/downloads/blocklist/${id}`, { method: 'DELETE' })
    notice.value = 'Blocklist entry removed.'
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
      class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-400"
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
        <Button v-else as-child size="sm" variant="outline">
          <RouterLink to="/settings/integrations">
            <RefreshCw class="mr-1.5 size-3.5" />
            Configure Prowlarr Sync
          </RouterLink>
        </Button>
        <Button size="sm" @click="openAddModal">
          <Plus class="mr-1.5 size-4" />
          Add Download Client
        </Button>
      </div>

      <div
        v-if="syncWarnings.length > 0"
        class="space-y-1 rounded-lg border border-amber-500/40 bg-amber-500/10 px-4 py-2.5 text-xs text-amber-800 dark:text-amber-300"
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
                    'border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-400': getClientStatus(c).state === 'ok',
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
                <Badge v-if="c.remove_completed === false" variant="outline" class="text-[10px] text-amber-700 dark:text-amber-400">
                  Keep Completed
                </Badge>
                <Badge v-if="c.remove_failed === false" variant="outline" class="text-[10px] text-amber-700 dark:text-amber-400">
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
                :disabled="Boolean(testingClients[c.id])"
                @click="testExisting(c.id)"
              >
                {{ testingClients[c.id] ? 'Testing…' : 'Test' }}
              </Button>
              <Button size="sm" variant="outline" @click="openEditModal(c)">
                <Pencil class="size-3.5" />
                Edit
              </Button>
              <Button
                size="icon"
                variant="ghost"
                class="size-10 sm:size-8"
                :aria-label="`Delete client ${c.name}`"
                @click="requestRemoveClient(c)"
              >
                <Trash2 class="size-4 text-muted-foreground" />
              </Button>
            </div>
          </CardContent>
        </Card>
      </div>
    </div>

    <!-- Add / Edit Download Client Modal (shared with Setup Wizard) -->
    <DownloadClientFormModal
      :open="showClientModal"
      :client="editingClient"
      @close="closeClientModal"
      @saved="onClientModalSaved"
    />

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
              <Label for="default-seed-ratio">Default Seed Ratio Limit</Label>
              <Input
                id="default-seed-ratio"
                v-model="defaultSeedRatio"
                type="number"
                step="0.1"
                min="0"
                class="h-10 sm:h-9 text-base sm:text-sm"
                placeholder="Leave blank to use client default (e.g. 1.0 or 2.0)"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="default-seed-time">Default Seed Time Limit (minutes)</Label>
              <Input
                id="default-seed-time"
                v-model="defaultSeedTimeMins"
                type="number"
                min="0"
                class="h-10 sm:h-9 text-base sm:text-sm"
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
                  class="-mr-1 inline-flex size-6 sm:size-5 items-center justify-center cursor-pointer text-muted-foreground hover:text-destructive"
                  :aria-label="`Remove blocked extension ${ext}`"
                  @click="removeBlockedExtension(ext)"
                >
                  <X class="size-3" />
                </button>
              </span>
            </div>
            <div class="flex max-w-xs gap-2">
              <Input
                v-model="newBlockedExt"
                aria-label="New blocked file extension"
                placeholder=".lnk or .exe"
                class="h-10 sm:h-8 font-mono text-base sm:text-xs"
                @keyup.enter.prevent="addBlockedExtension"
              />
              <Button size="sm" variant="outline" class="h-10 sm:h-8" @click="addBlockedExtension">Add</Button>
            </div>
          </div>

          <div class="grid gap-4 border-t pt-4 sm:grid-cols-2 lg:grid-cols-3">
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
            class="flex items-center justify-between gap-2 rounded border px-3 py-2"
          >
            <div class="min-w-0 flex-1">
              <span class="font-medium">{{ c.name }}</span>
              <span class="ml-2 break-all font-mono text-muted-foreground">
                {{ c.seed_relocate_path || 'Disabled (import in-place)' }}
              </span>
            </div>
            <Button size="sm" variant="outline" class="shrink-0" @click="openEditModal(c)">Edit</Button>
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
              @click="requestDeleteCurrentDelayProfile"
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

          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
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
          <label
            class="flex items-center gap-1.5 text-xs text-muted-foreground"
            :class="auth.readOnlyMode ? 'cursor-not-allowed opacity-60' : 'cursor-pointer'"
          >
            <input
              v-model="deleteQueueFiles"
              type="checkbox"
              :disabled="auth.readOnlyMode"
              class="accent-destructive"
            />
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

      <template v-else>
        <!-- Mobile stacked queue cards -->
        <div class="space-y-2 md:hidden">
          <div
            v-for="item in queue.items"
            :key="`${item.client_id}-${item.external_id}`"
            class="rounded-md border p-3 space-y-2 text-xs"
          >
            <div class="flex items-start justify-between gap-2">
              <div class="min-w-0 flex-1 font-medium break-all">{{ item.title }}</div>
              <Badge
                :variant="item.status === 'failed' ? 'destructive' : 'secondary'"
                class="shrink-0 uppercase text-[10px]"
              >
                {{ item.status }}
              </Badge>
            </div>
            <div v-if="item.mapped_output_path" class="font-mono text-[11px] text-muted-foreground break-all">
              {{ item.mapped_output_path }}
            </div>
            <div v-if="item.error_message" class="text-[11px] text-destructive break-all">
              {{ item.error_message }}
            </div>
            <div class="flex flex-wrap items-center gap-2 text-muted-foreground">
              <span>{{ item.client_name }}</span>
              <span>· {{ item.progress_pct.toFixed(1) }}%</span>
              <span>· {{ formatSize(item.size_bytes) }}</span>
              <span>· {{ formatSpeed(item.download_speed_bps) }}</span>
            </div>
            <div class="flex items-center gap-2 pt-1">
              <Button
                size="sm"
                variant="outline"
                class="flex-1 min-h-10"
                @click="requestRemoveQueue(item, false)"
              >
                <Trash2 class="mr-1.5 size-3.5" />
                Remove
              </Button>
              <Button
                size="sm"
                variant="outline"
                class="flex-1 min-h-10 text-destructive"
                @click="requestRemoveQueue(item, true)"
              >
                <Ban class="mr-1.5 size-3.5" />
                Blocklist
              </Button>
            </div>
          </div>
        </div>

        <!-- Desktop table -->
        <div class="hidden md:block overflow-x-auto rounded-md border">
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
                    <Button
                      size="icon"
                      variant="ghost"
                      class="size-8"
                      title="Remove"
                      :aria-label="`Remove ${item.title}`"
                      @click="requestRemoveQueue(item, false)"
                    >
                      <Trash2 class="size-3.5" />
                    </Button>
                    <Button
                      size="icon"
                      variant="ghost"
                      class="size-8"
                      title="Remove & Blocklist"
                      :aria-label="`Remove and blocklist ${item.title}`"
                      @click="requestRemoveQueue(item, true)"
                    >
                      <Ban class="size-3.5 text-destructive" />
                    </Button>
                  </div>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </template>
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
          <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
            <div class="space-y-1.5">
              <Label for="map-host">Client Host (or * for all)</Label>
              <Input
                id="map-host"
                v-model="mapHost"
                class="h-10 sm:h-9 text-base sm:text-sm"
                placeholder="* or download-client-host"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="map-remote">Remote Path (Client sees)</Label>
              <Input
                id="map-remote"
                v-model="mapRemote"
                class="h-10 sm:h-9 text-base sm:text-sm"
                placeholder="/downloads"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="map-local">Local Path (Marquee sees)</Label>
              <div class="flex gap-2">
                <Input
                  id="map-local"
                  v-model="mapLocal"
                  class="h-10 sm:h-9 flex-1 text-base sm:text-sm font-mono"
                  placeholder="/data/usenet/complete"
                />
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  class="h-10 sm:h-9 shrink-0"
                  @click="showMapLocalBrowser = !showMapLocalBrowser"
                >
                  Browse
                </Button>
              </div>
            </div>
          </div>
          <FolderBrowser
            v-if="showMapLocalBrowser"
            :initial-path="mapLocal || '/'"
            @select="(p) => { mapLocal = p; showMapLocalBrowser = false }"
            @cancel="showMapLocalBrowser = false"
          />
          <Button
            size="sm"
            class="min-h-10 sm:min-h-9"
            :disabled="savingMapping || !mapHost.trim() || !mapRemote.trim() || !mapLocal.trim()"
            @click="addMapping"
          >
            <Plus class="mr-1.5 size-4" />
            {{ savingMapping ? 'Adding…' : 'Add Mapping' }}
          </Button>

          <div v-if="mappings.length > 0" class="space-y-2 pt-2">
            <div
              v-for="m in mappings"
              :key="m.id"
              class="flex items-center justify-between gap-2 rounded border px-3 py-2 text-xs font-mono"
            >
              <span class="min-w-0 flex-1 break-all">{{ m.host }}: {{ m.remote_path }} → {{ m.local_path }}</span>
              <Button
                size="icon"
                variant="ghost"
                class="size-10 sm:size-8 shrink-0"
                :aria-label="`Delete mapping ${m.remote_path}`"
                @click="requestRemoveMapping(m)"
              >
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
              class="flex items-center justify-between gap-2 rounded border px-3 py-2 text-xs"
            >
              <div class="min-w-0 flex-1">
                <div class="break-all font-mono">{{ b.release_title }}</div>
                <div class="text-muted-foreground">{{ b.protocol }} · {{ b.reason }}</div>
              </div>
              <Button
                size="icon"
                variant="ghost"
                class="size-10 sm:size-8 shrink-0"
                :aria-label="`Remove blocklist entry ${b.release_title}`"
                @click="requestRemoveBlocklistEntry(b)"
              >
                <Trash2 class="size-3.5 text-muted-foreground" />
              </Button>
            </div>
          </div>
        </CardContent>
      </Card>
    </div>

    <!-- Confirmation Modal -->
    <div
      v-if="confirmDialog"
      role="dialog"
      aria-modal="true"
      :aria-label="confirmDialog.title"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4 backdrop-blur-xs"
    >
      <Card class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden shadow-2xl">
        <CardHeader class="shrink-0">
          <CardTitle class="text-base text-destructive">{{ confirmDialog.title }}</CardTitle>
          <CardDescription class="break-all">{{ confirmDialog.description }}</CardDescription>
        </CardHeader>
        <div class="flex shrink-0 justify-end gap-2 border-t px-6 py-3">
          <Button
            size="sm"
            variant="ghost"
            class="min-h-10 sm:min-h-9"
            :disabled="confirmBusy"
            @click="closeConfirm"
          >
            Cancel
          </Button>
          <Button
            size="sm"
            variant="destructive"
            class="min-h-10 sm:min-h-9"
            :disabled="confirmBusy"
            @click="executeConfirm"
          >
            {{ confirmBusy ? 'Working…' : confirmDialog.confirmLabel }}
          </Button>
        </div>
      </Card>
    </div>
  </div>
</template>

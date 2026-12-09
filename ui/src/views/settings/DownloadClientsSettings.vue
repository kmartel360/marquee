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
import { useI18n } from 'vue-i18n'
import DownloadClientFormModal from '@/components/DownloadClientFormModal.vue'
import FolderBrowser from '@/components/FolderBrowser.vue'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

const { t } = useI18n()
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
  { id: 'clients', label: t('settingsDownloads.tabClients'), icon: Download, count: clients.value.length },
  { id: 'seeding', label: t('settingsDownloads.tabSeeding'), icon: HardDrive },
  { id: 'delay', label: t('settingsDownloads.tabDelay'), icon: Clock, count: delayProfiles.value.length },
  { id: 'queue', label: t('settingsDownloads.tabQueue'), icon: RefreshCw },
  { id: 'mappings', label: t('settingsDownloads.tabMappings'), icon: FolderSync },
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
    return { state: 'disabled', label: t('settingsDownloads.statusDisabled'), error: null }
  }
  const override = clientStatusOverrides.value[c.id]
  if (override) {
    return override.ok
      ? { state: 'ok', label: t('settingsDownloads.statusWorking'), error: null }
      : { state: 'error', label: t('settingsDownloads.statusNotWorking'), error: override.error }
  }
  const qClient = queue.value?.clients.find((qc) => qc.client_id === c.id)
  if (qClient) {
    return qClient.ok
      ? { state: 'ok', label: t('settingsDownloads.statusWorking'), error: null }
      : { state: 'error', label: t('settingsDownloads.statusNotWorking'), error: qClient.error }
  }
  if (loadingQueue.value) {
    return { state: 'checking', label: t('settingsDownloads.statusChecking'), error: null }
  }
  if (c.last_error) {
    return { state: 'error', label: t('settingsDownloads.statusNotWorking'), error: c.last_error }
  }
  return { state: 'unknown', label: t('settingsDownloads.statusUntested'), error: null }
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
        ? t('settingsDownloads.delaySummaryUsenetFallback', { mins: dpFallbackDelayMins.value })
        : t('settingsDownloads.delaySummaryUsenetNoFallback'),
    )
  } else if (dpPreferredProtocol.value === 'torrent') {
    parts.push(
      dpFallbackDelayMins.value > 0
        ? t('settingsDownloads.delaySummaryTorrentFallback', { mins: dpFallbackDelayMins.value })
        : t('settingsDownloads.delaySummaryTorrentNoFallback'),
    )
  } else {
    parts.push(t('settingsDownloads.delaySummaryScoreOnly'))
  }
  const maxQual = Math.max(dpUsenetDelayMins.value || 0, dpTorrentDelayMins.value || 0)
  if (maxQual > 0) {
    const bypassNote = dpBypassHighest.value ? t('settingsDownloads.delaySummaryBypassNote') : ''
    parts.push(t('settingsDownloads.delaySummaryQualityWait', { mins: maxQual, bypassNote }))
  } else {
    parts.push(t('settingsDownloads.delaySummaryImmediate'))
  }
  if (dpMinUsenetAgeMins.value > 0) {
    parts.push(t('settingsDownloads.delaySummaryUsenetAge', { mins: dpMinUsenetAgeMins.value }))
  }
  if (broadcastPreAirGuard.value) {
    parts.push(t('settingsDownloads.delaySummaryPreAirGuard'))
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
          .map((tag) => tag.trim())
          .filter(Boolean)
    const cfThresh =
      dpBypassCfScore.value.trim() === '' ? null : Number.parseInt(dpBypassCfScore.value, 10)
    const payload = {
      name: dpName.value.trim() || t('settingsDownloads.defaultDelayProfileName'),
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
    notice.value = isEdit
      ? t('settingsDownloads.delayUpdatedNotice', { name: saved.name })
      : t('settingsDownloads.delayCreatedNotice', { name: saved.name })
    delayProfiles.value = await apiFetch<DelayProfileItem[]>('/api/v1/settings/delay-profiles')
    selectDelayProfile(saved)
  } catch (err) {
    error.value = formatApiError(err, t('settingsDownloads.delaySaveFailed'))
  } finally {
    savingDelay.value = false
  }
}

function requestDeleteCurrentDelayProfile() {
  const target = delayProfiles.value.find((d) => d.id === editingDelayId.value)
  if (!target || target.is_default) return
  openConfirm({
    title: t('settingsDownloads.deleteDelayTitle'),
    description: t('settingsDownloads.deleteDelayDesc', { name: target.name }),
    confirmLabel: t('settingsDownloads.deleteDelayConfirm'),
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
    notice.value = t('settingsDownloads.delayDeletedNotice', { name: p.name })
    delayProfiles.value = await apiFetch<DelayProfileItem[]>('/api/v1/settings/delay-profiles')
    const def = delayProfiles.value.find((d) => d.is_default) ?? delayProfiles.value[0]
    if (def) selectDelayProfile(def)
  } catch (err) {
    error.value = formatApiError(err, t('settingsDownloads.delayDeleteFailed'))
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
    error.value = formatApiError(err, t('settingsDownloads.loadFailed'))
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
    notice.value = t('settingsDownloads.prowlarrSyncComplete', { summary: res.summary })
    await loadAll()
  } catch (err) {
    error.value = formatApiError(err, t('settingsDownloads.prowlarrSyncFailed'))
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
      error.value = formatApiError(err, t('settingsDownloads.queueLoadFailed'))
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
    const msg = formatApiError(err, t('settingsDownloads.testFailed'))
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
    title: t('settingsDownloads.deleteClientTitle'),
    description: t('settingsDownloads.deleteClientDesc', { name: c.name }),
    confirmLabel: t('settingsDownloads.deleteClientConfirm'),
    onConfirm: () => removeClient(c.id),
  })
}

async function removeClient(id: string) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/downloads/clients/${id}`, { method: 'DELETE' })
    notice.value = t('settingsDownloads.clientDeletedNotice')
    await loadAll()
  } catch (err) {
    error.value = formatApiError(err, t('settingsDownloads.clientDeleteFailed'))
  }
}

async function addMapping() {
  if (savingMapping.value) return
  if (!mapHost.value.trim() || !mapRemote.value.trim() || !mapLocal.value.trim()) {
    error.value = t('settingsDownloads.mappingFieldsRequired')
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
    notice.value = t('settingsDownloads.mappingAddedNotice')
    await loadAll()
  } catch (err) {
    error.value = formatApiError(err, t('settingsDownloads.mappingAddFailed'))
  } finally {
    savingMapping.value = false
  }
}

function requestRemoveMapping(m: RemoteMapping) {
  openConfirm({
    title: t('settingsDownloads.deleteMappingTitle'),
    description: t('settingsDownloads.deleteMappingDesc', {
      host: m.host,
      remote: m.remote_path,
      local: m.local_path,
    }),
    confirmLabel: t('settingsDownloads.deleteMappingConfirm'),
    onConfirm: () => removeMapping(m.id),
  })
}

async function removeMapping(id: string) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/downloads/mappings/${id}`, { method: 'DELETE' })
    notice.value = t('settingsDownloads.mappingDeletedNotice')
    await loadAll()
  } catch (err) {
    error.value = formatApiError(err, t('settingsDownloads.mappingDeleteFailed'))
  }
}

function requestRemoveQueue(item: QueueItem, blocklistItem: boolean) {
  const willDeleteFiles = deleteQueueFiles.value && !auth.readOnlyMode
  const fileNote = willDeleteFiles
    ? t('settingsDownloads.queueFileNoteDelete')
    : t('settingsDownloads.queueFileNoteKeep')
  openConfirm({
    title: blocklistItem
      ? t('settingsDownloads.removeBlocklistQueueTitle')
      : t('settingsDownloads.removeQueueTitle'),
    description: blocklistItem
      ? t('settingsDownloads.removeBlocklistQueueDesc', {
          title: item.title,
          client: item.client_name,
          fileNote,
        })
      : t('settingsDownloads.removeQueueDesc', {
          title: item.title,
          client: item.client_name,
          fileNote,
        }),
    confirmLabel: blocklistItem
      ? t('settingsDownloads.removeBlocklistQueueConfirm')
      : t('settingsDownloads.removeQueueConfirm'),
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
    notice.value = blocklistItem
      ? t('settingsDownloads.queueRemovedBlocklisted')
      : t('settingsDownloads.queueRemoved')
    await Promise.all([refreshQueue(), loadAll()])
  } catch (err) {
    error.value = formatApiError(err, t('settingsDownloads.queueRemoveFailed'))
  }
}

function requestRemoveBlocklistEntry(b: BlocklistItem) {
  openConfirm({
    title: t('settingsDownloads.removeBlocklistTitle'),
    description: t('settingsDownloads.removeBlocklistDesc', { title: b.release_title }),
    confirmLabel: t('settingsDownloads.removeBlocklistConfirm'),
    onConfirm: () => removeBlocklistEntry(b.id),
  })
}

async function removeBlocklistEntry(id: string) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/downloads/blocklist/${id}`, { method: 'DELETE' })
    notice.value = t('settingsDownloads.blocklistRemovedNotice')
    await loadAll()
  } catch (err) {
    error.value = formatApiError(err, t('settingsDownloads.blocklistRemoveFailed'))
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
    notice.value = t('settingsDownloads.seedingSavedNotice')
  } catch (err) {
    error.value = formatApiError(err, t('settingsDownloads.seedingSaveFailed'))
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
      :aria-label="t('settingsDownloads.tabsAria')"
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
          {{ syncingProwlarr ? t('settingsDownloads.syncing') : t('settingsDownloads.syncFromProwlarr') }}
        </Button>
        <Button v-else as-child size="sm" variant="outline">
          <RouterLink to="/settings/integrations">
            <RefreshCw class="mr-1.5 size-3.5" />
            {{ t('settingsDownloads.configureProwlarrSync') }}
          </RouterLink>
        </Button>
        <Button size="sm" @click="openAddModal">
          <Plus class="mr-1.5 size-4" />
          {{ t('settingsDownloads.addDownloadClient') }}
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
        {{ t('settingsDownloads.emptyClients') }}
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
                  {{ t('settingsDownloads.keepCompletedBadge') }}
                </Badge>
                <Badge v-if="c.remove_failed === false" variant="outline" class="text-[10px] text-amber-700 dark:text-amber-400">
                  {{ t('settingsDownloads.keepFailedBadge') }}
                </Badge>
                <span class="text-xs text-muted-foreground">{{ t('settingsDownloads.priorityLabel', { priority: c.priority }) }}</span>
              </div>
              <div class="font-mono text-xs text-muted-foreground break-all">{{ c.base_url }}</div>
              <div class="text-xs text-muted-foreground">
                {{ t('settingsDownloads.categoriesLine', { movies: c.category_movies, tv: c.category_tv, anime: c.category_anime }) }}
                <span v-if="c.seed_relocate_path" class="ml-1 font-mono text-foreground">
                  {{ t('settingsDownloads.relocateSuffix', { path: c.seed_relocate_path }) }}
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
                {{ testingClients[c.id] ? t('settingsDownloads.testing') : t('settingsDownloads.test') }}
              </Button>
              <Button size="sm" variant="outline" @click="openEditModal(c)">
                <Pencil class="size-3.5" />
                {{ t('common.edit') }}
              </Button>
              <Button
                size="icon"
                variant="ghost"
                class="size-10 sm:size-8"
                :aria-label="t('settingsDownloads.deleteClientAria', { name: c.name })"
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
          <CardTitle class="text-base">{{ t('settingsDownloads.seedingDefaultsTitle') }}</CardTitle>
          <CardDescription>
            {{ t('settingsDownloads.seedingDefaultsDesc') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="grid gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="default-seed-ratio">{{ t('settingsDownloads.defaultSeedRatioLabel') }}</Label>
              <Input
                id="default-seed-ratio"
                v-model="defaultSeedRatio"
                type="number"
                step="0.1"
                min="0"
                class="h-10 sm:h-9 text-base sm:text-sm"
                :placeholder="t('settingsDownloads.defaultSeedRatioPlaceholder')"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="default-seed-time">{{ t('settingsDownloads.defaultSeedTimeLabel') }}</Label>
              <Input
                id="default-seed-time"
                v-model="defaultSeedTimeMins"
                type="number"
                min="0"
                class="h-10 sm:h-9 text-base sm:text-sm"
                :placeholder="t('settingsDownloads.defaultSeedTimePlaceholder')"
              />
            </div>
          </div>

          <label class="flex cursor-pointer items-center gap-2 text-sm">
            <input v-model="warnOnCopyFallback" type="checkbox" class="accent-primary" />
            {{ t('settingsDownloads.warnCopyFallback') }}
          </label>

          <div class="flex justify-end">
            <Button size="sm" :disabled="savingSeeding || !automationCfg" @click="saveSeedingDefaults">
              {{ savingSeeding ? t('common.saving') : t('settingsDownloads.saveSeedingHygiene') }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle class="text-base">{{ t('settingsDownloads.hygieneTitle') }}</CardTitle>
          <CardDescription>
            {{ t('settingsDownloads.hygieneDesc') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4 text-xs">
          <div class="space-y-2.5">
            <label class="flex cursor-pointer items-center gap-2 text-sm">
              <input v-model="malwareBlockerEnabled" type="checkbox" class="accent-primary" />
              {{ t('settingsDownloads.enableMalwareBlocker') }}
            </label>
            <label class="flex cursor-pointer items-center gap-2 text-sm">
              <input v-model="blockNoVideoTorrents" type="checkbox" class="accent-primary" />
              {{ t('settingsDownloads.blockNoVideoTorrents') }}
            </label>
          </div>

          <div class="space-y-2">
            <Label>{{ t('settingsDownloads.blockedExtensionsLabel') }}</Label>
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
                  :aria-label="t('settingsDownloads.removeExtAria', { ext })"
                  @click="removeBlockedExtension(ext)"
                >
                  <X class="size-3" />
                </button>
              </span>
            </div>
            <div class="flex max-w-xs gap-2">
              <Input
                v-model="newBlockedExt"
                :aria-label="t('settingsDownloads.newExtAria')"
                :placeholder="t('settingsDownloads.newExtPlaceholder')"
                class="h-10 sm:h-8 font-mono text-base sm:text-xs"
                @keyup.enter.prevent="addBlockedExtension"
              />
              <Button size="sm" variant="outline" class="h-10 sm:h-8" @click="addBlockedExtension">{{ t('settingsDownloads.add') }}</Button>
            </div>
          </div>

          <div class="grid gap-4 border-t pt-4 sm:grid-cols-2 lg:grid-cols-3">
            <div class="space-y-2">
              <label class="flex cursor-pointer items-center gap-2 font-medium">
                <input v-model="stalledCleanupEnabled" type="checkbox" class="accent-primary" />
                {{ t('settingsDownloads.autoCleanStalled') }}
              </label>
              <p class="text-[11px] text-muted-foreground">
                {{ t('settingsDownloads.autoCleanStalledHint') }}
              </p>
            </div>
            <div class="space-y-1.5">
              <Label>{{ t('settingsDownloads.maxStalledMinsLabel') }}</Label>
              <Input v-model.number="maxStalledMins" type="number" min="5" max="10080" class="h-9 sm:h-8 text-base sm:text-xs" />
            </div>
            <div class="space-y-1.5">
              <Label>{{ t('settingsDownloads.maxMetadataMinsLabel') }}</Label>
              <Input v-model.number="maxMetadataMins" type="number" min="1" max="1440" class="h-9 sm:h-8 text-base sm:text-xs" />
            </div>
          </div>

          <div class="flex justify-end border-t pt-4">
            <Button size="sm" class="h-10 sm:h-8" :disabled="savingSeeding || !automationCfg" @click="saveSeedingDefaults">
              {{ savingSeeding ? t('common.saving') : t('settingsDownloads.saveSeedingHygiene') }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle class="text-base">{{ t('settingsDownloads.relocationTitle') }}</CardTitle>
          <CardDescription>
            {{ t('settingsDownloads.relocationDesc') }}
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
                {{ c.seed_relocate_path || t('settingsDownloads.relocationDisabled') }}
              </span>
            </div>
            <Button size="sm" variant="outline" class="shrink-0" @click="openEditModal(c)">{{ t('common.edit') }}</Button>
          </div>
          <p
            v-if="clients.filter((cl) => cl.protocol === 'torrent').length === 0"
            class="text-muted-foreground"
          >
            {{ t('settingsDownloads.noTorrentClients') }}
          </p>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle class="text-base">{{ t('settingsDownloads.crossSeedTitle') }}</CardTitle>
          <CardDescription>
            {{ t('settingsDownloads.crossSeedDescPrefix') }} <code>infoHash</code> {{ t('settingsDownloads.crossSeedDescAnd') }} <code>path</code> {{ t('settingsDownloads.crossSeedDescSuffix') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label>{{ t('settingsDownloads.webhookUrlLabel') }}</Label>
              <Input
                v-model="crossSeedWebhookUrl"
                class="text-base sm:text-sm"
                placeholder="http://cross-seed:2468/api/webhook"
              />
            </div>
            <div class="space-y-1.5">
              <Label>{{ t('settingsDownloads.apiKeyOptionalLabel') }}</Label>
              <div class="flex items-center gap-2">
                <Input
                  v-model="crossSeedApiKey"
                  type="password"
                  class="text-base sm:text-sm"
                  :placeholder="
                    clearCrossSeedApiKey
                      ? t('settingsDownloads.crossSeedKeyPlaceholderClear')
                      : hasCrossSeedApiKey
                        ? t('settingsDownloads.crossSeedKeyPlaceholderSaved')
                        : t('settingsDownloads.crossSeedKeyPlaceholderNew')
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
                  {{ t('settingsDownloads.clear') }}
                </Button>
              </div>
            </div>
          </div>
          <div class="flex justify-end">
            <Button size="sm" :disabled="savingSeeding || !automationCfg" @click="saveSeedingDefaults">
              {{ savingSeeding ? t('common.saving') : t('settingsDownloads.saveCrossSeed') }}
            </Button>
          </div>
        </CardContent>
      </Card>
    </div>

    <!-- TAB 1.75: DELAY PROFILES -->
    <div v-if="activeTab === 'delay'" class="space-y-4">
      <Card>
        <CardHeader class="p-4 sm:p-6">
          <CardTitle class="text-base">{{ t('settingsDownloads.hybridProtocolLabel') }}</CardTitle>
          <CardDescription>
            {{ t('settingsDownloads.hybridProtocolDesc') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-3 p-4 pt-0 sm:p-6 sm:pt-0">
          <div class="flex flex-col gap-2 sm:flex-row sm:items-center">
            <select
              v-model="protocolPreference"
              :aria-label="t('settingsDownloads.hybridProtocolLabel')"
              class="flex h-10 sm:h-9 w-full sm:max-w-md rounded-md border border-input bg-background px-3 py-1 text-base sm:text-xs"
            >
              <option value="score_only">{{ t('settingsDownloads.protocolScoreOnly') }}</option>
              <option value="usenet_first">{{ t('settingsDownloads.protocolUsenetFirst') }}</option>
              <option value="torrent_first">{{ t('settingsDownloads.protocolTorrentFirst') }}</option>
            </select>
            <Button
              size="sm"
              class="h-10 sm:h-9 shrink-0 self-start sm:self-auto"
              :disabled="savingSeeding || !automationCfg"
              @click="saveSeedingDefaults"
            >
              {{ savingSeeding ? t('common.saving') : t('settingsDownloads.saveProtocolPreference') }}
            </Button>
          </div>

          <div class="grid grid-cols-1 gap-2 lg:grid-cols-3 text-xs">
            <div
              class="rounded-lg border p-3 transition-colors"
              :class="protocolPreference === 'score_only' ? 'border-primary bg-primary/5' : 'bg-muted/30'"
            >
              <div class="font-semibold text-foreground">{{ t('settingsDownloads.protocolScoreOnly') }}</div>
              <p class="mt-1 text-muted-foreground leading-relaxed">
                {{ t('settingsDownloads.protocolScoreOnlyDesc') }}
              </p>
            </div>
            <div
              class="rounded-lg border p-3 transition-colors"
              :class="protocolPreference === 'usenet_first' ? 'border-primary bg-primary/5' : 'bg-muted/30'"
            >
              <div class="font-semibold text-foreground">{{ t('settingsDownloads.protocolUsenetFirst') }}</div>
              <p class="mt-1 text-muted-foreground leading-relaxed">
                {{ t('settingsDownloads.protocolUsenetFirstDesc') }}
              </p>
            </div>
            <div
              class="rounded-lg border p-3 transition-colors"
              :class="protocolPreference === 'torrent_first' ? 'border-primary bg-primary/5' : 'bg-muted/30'"
            >
              <div class="font-semibold text-foreground">{{ t('settingsDownloads.protocolTorrentFirst') }}</div>
              <p class="mt-1 text-muted-foreground leading-relaxed">
                {{ t('settingsDownloads.protocolTorrentFirstDesc') }}
              </p>
            </div>
          </div>
        </CardContent>
      </Card>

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
            <Badge v-if="p.is_default" variant="secondary" class="ml-1.5 text-[10px]">{{ t('settingsDownloads.defaultBadge') }}</Badge>
            <Badge v-if="!p.enabled" variant="outline" class="ml-1.5 text-[10px] text-muted-foreground">{{ t('settingsDownloads.statusDisabled') }}</Badge>
          </Button>
        </div>
        <Button size="sm" variant="outline" @click="startNewDelayProfile">
          <Plus class="mr-1.5 size-3.5" />
          {{ t('settingsDownloads.newTagProfile') }}
        </Button>
      </div>

      <Card>
        <CardHeader class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="text-base">
              {{ editingDelayId ? t('settingsDownloads.editDelayProfileTitle', { name: dpName }) : t('settingsDownloads.createDelayProfileTitle') }}
            </CardTitle>
            <CardDescription>
              {{ t('settingsDownloads.delayProfileDesc') }}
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
              {{ t('common.delete') }}
            </Button>
            <Button size="sm" :disabled="savingDelay" @click="saveDelayProfile">
              {{ savingDelay ? t('common.saving') : t('settingsDownloads.saveDelayProfile') }}
            </Button>
          </div>
        </CardHeader>
        <CardContent class="space-y-5">
          <!-- Live Plain-English Summary -->
          <div class="rounded-lg border border-primary/30 bg-primary/5 p-3 text-xs text-foreground">
            <span class="font-semibold text-primary">{{ t('settingsDownloads.behaviorLabel') }}</span>
            {{ liveDelaySummary }}
          </div>

          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
            <div class="space-y-1.5">
              <Label>{{ t('settingsDownloads.profileNameLabel') }}</Label>
              <Input v-model="dpName" class="text-base sm:text-sm" :placeholder="t('settingsDownloads.profileNamePlaceholder')" />
            </div>
            <div v-if="!editingDelayIsDefault" class="space-y-1.5">
              <Label>{{ t('settingsDownloads.tagsLabel') }}</Label>
              <Input v-model="dpTagsText" class="text-base sm:text-sm" :placeholder="t('settingsDownloads.tagsPlaceholder')" />
            </div>
            <div class="space-y-1.5">
              <Label>{{ t('settingsDownloads.priorityFieldLabel') }}</Label>
              <Input v-model.number="dpPriority" type="number" min="1" max="100" class="text-base sm:text-sm" />
            </div>
          </div>
          <label class="flex min-h-10 cursor-pointer items-center gap-2 text-xs sm:min-h-0">
            <input v-model="dpEnabled" type="checkbox" class="size-4 accent-primary" />
            <span>{{ t('settingsDownloads.delayProfileEnabled') }}</span>
          </label>

          <!-- Source Priority Cards -->
          <div class="space-y-2">
            <Label>{{ t('settingsDownloads.sourcePriorityLabel') }}</Label>
            <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-3">
              <button
                type="button"
                class="min-h-10 cursor-pointer rounded-lg border p-3 text-left text-xs transition-colors"
                :class="dpPreferredProtocol === 'usenet' ? 'border-primary bg-primary/10' : 'bg-card hover:bg-accent/50'"
                @click="dpPreferredProtocol = 'usenet'"
              >
                <div class="font-semibold">{{ t('settingsDownloads.preferUsenetTitle') }}</div>
                <p class="mt-0.5 text-muted-foreground">{{ t('settingsDownloads.preferUsenetDesc') }}</p>
              </button>
              <button
                type="button"
                class="min-h-10 cursor-pointer rounded-lg border p-3 text-left text-xs transition-colors"
                :class="dpPreferredProtocol === 'torrent' ? 'border-primary bg-primary/10' : 'bg-card hover:bg-accent/50'"
                @click="dpPreferredProtocol = 'torrent'"
              >
                <div class="font-semibold">{{ t('settingsDownloads.preferTorrentsTitle') }}</div>
                <p class="mt-0.5 text-muted-foreground">{{ t('settingsDownloads.preferTorrentsDesc') }}</p>
              </button>
              <button
                type="button"
                class="min-h-10 cursor-pointer rounded-lg border p-3 text-left text-xs transition-colors"
                :class="dpPreferredProtocol === 'none' ? 'border-primary bg-primary/10' : 'bg-card hover:bg-accent/50'"
                @click="dpPreferredProtocol = 'none'"
              >
                <div class="font-semibold">{{ t('settingsDownloads.bestScoreTitle') }}</div>
                <p class="mt-0.5 text-muted-foreground">{{ t('settingsDownloads.bestScoreDesc') }}</p>
              </button>
            </div>
            <div v-if="dpPreferredProtocol !== 'none'" class="max-w-xs space-y-1.5 pt-1">
              <Label class="text-xs">{{ t('settingsDownloads.fallbackWindowLabel') }}</Label>
              <Input v-model.number="dpFallbackDelayMins" type="number" min="0" max="10080" class="text-base sm:text-sm" />
            </div>
          </div>

          <!-- Quality Patience Presets -->
          <div class="space-y-2 border-t pt-4">
            <Label>{{ t('settingsDownloads.qualityPatienceLabel') }}</Label>
            <div class="flex flex-wrap gap-1.5">
              <Button
                v-for="opt in [
                  { k: '0', label: t('settingsDownloads.presetImmediate') },
                  { k: '60', label: t('settingsDownloads.presetShort') },
                  { k: '180', label: t('settingsDownloads.presetBalanced') },
                  { k: '360', label: t('settingsDownloads.presetOvernight') },
                  { k: 'custom', label: t('settingsDownloads.presetCustom') },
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
                <Label class="text-xs">{{ t('settingsDownloads.usenetQualityWaitLabel') }}</Label>
                <Input v-model.number="dpUsenetDelayMins" type="number" min="0" max="10080" class="text-base sm:text-sm" />
              </div>
              <div class="space-y-1.5">
                <Label class="text-xs">{{ t('settingsDownloads.torrentQualityWaitLabel') }}</Label>
                <Input v-model.number="dpTorrentDelayMins" type="number" min="0" max="10080" class="text-base sm:text-sm" />
              </div>
            </div>
          </div>

          <!-- Cutoff Bypass, Usenet Propagation & TVMaze Pre-Air Guard -->
          <div class="grid grid-cols-1 gap-4 border-t pt-4 sm:grid-cols-2">
            <div class="space-y-2.5">
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-xs sm:min-h-0">
                <input v-model="dpBypassHighest" type="checkbox" class="accent-primary" />
                <span>{{ t('settingsDownloads.bypassHighestLabel') }}</span>
              </label>
              <div class="space-y-1.5">
                <Label class="text-xs">{{ t('settingsDownloads.bypassCfLabel') }}</Label>
                <Input
                  v-model="dpBypassCfScore"
                  type="number"
                  class="text-base sm:text-sm"
                  :placeholder="t('settingsDownloads.bypassCfPlaceholder')"
                />
              </div>
            </div>

            <div class="space-y-2.5">
              <div class="space-y-1.5">
                <Label class="text-xs">{{ t('settingsDownloads.minUsenetAgeLabel', { mins: dpMinUsenetAgeMins }) }}</Label>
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
                <span>{{ t('settingsDownloads.preAirGuardLabel') }}</span>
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
            {{
              ch.ok
                ? t('settingsDownloads.clientQueueItems', { name: ch.client_name, count: ch.items_count })
                : t('settingsDownloads.clientQueueError', { name: ch.client_name, error: ch.error })
            }}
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
            <span>{{ t('settingsDownloads.deleteFilesOnRemove') }}</span>
          </label>
          <Button size="sm" variant="outline" :disabled="loadingQueue" @click="refreshQueue">
            <RefreshCw class="mr-1.5 size-3.5" :class="{ 'animate-spin': loadingQueue }" />
            {{ t('common.refresh') }}
          </Button>
        </div>
      </div>

      <div
        v-if="!queue || queue.items.length === 0"
        class="rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground"
      >
        {{ t('settingsDownloads.queueEmpty') }}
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
                {{ t('settingsDownloads.removeQueueConfirm') }}
              </Button>
              <Button
                size="sm"
                variant="outline"
                class="flex-1 min-h-10 text-destructive"
                @click="requestRemoveQueue(item, true)"
              >
                <Ban class="mr-1.5 size-3.5" />
                {{ t('settingsDownloads.blocklistAction') }}
              </Button>
            </div>
          </div>
        </div>

        <!-- Desktop table -->
        <div class="hidden md:block overflow-x-auto rounded-md border">
          <table class="w-full text-left text-xs">
            <thead class="border-b bg-muted/40 text-muted-foreground">
              <tr>
                <th class="px-3 py-2">{{ t('settingsDownloads.colStatus') }}</th>
                <th class="px-3 py-2">{{ t('settingsDownloads.colTitleOutput') }}</th>
                <th class="px-3 py-2">{{ t('settingsDownloads.colClient') }}</th>
                <th class="px-3 py-2">{{ t('settingsDownloads.colProgress') }}</th>
                <th class="px-3 py-2">{{ t('settingsDownloads.colSize') }}</th>
                <th class="px-3 py-2">{{ t('settingsDownloads.colSpeed') }}</th>
                <th class="px-3 py-2">{{ t('settingsDownloads.colActions') }}</th>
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
                      :title="t('settingsDownloads.removeQueueConfirm')"
                      :aria-label="t('settingsDownloads.removeAria', { title: item.title })"
                      @click="requestRemoveQueue(item, false)"
                    >
                      <Trash2 class="size-3.5" />
                    </Button>
                    <Button
                      size="icon"
                      variant="ghost"
                      class="size-8"
                      :title="t('settingsDownloads.removeBlocklistQueueConfirm')"
                      :aria-label="t('settingsDownloads.removeBlocklistAria', { title: item.title })"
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
          <CardTitle class="text-base">{{ t('settingsDownloads.mappingsTitle') }}</CardTitle>
          <CardDescription>
            {{ t('settingsDownloads.mappingsDescPrefix') }} <code>/downloads</code>{{ t('settingsDownloads.mappingsDescMiddle') }} <code>/data/downloads</code>{{ t('settingsDownloads.mappingsDescSuffix') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
            <div class="space-y-1.5">
              <Label for="map-host">{{ t('settingsDownloads.clientHostLabel') }}</Label>
              <Input
                id="map-host"
                v-model="mapHost"
                class="h-10 sm:h-9 text-base sm:text-sm"
                :placeholder="t('settingsDownloads.clientHostPlaceholder')"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="map-remote">{{ t('settingsDownloads.remotePathLabel') }}</Label>
              <Input
                id="map-remote"
                v-model="mapRemote"
                class="h-10 sm:h-9 text-base sm:text-sm"
                placeholder="/downloads"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="map-local">{{ t('settingsDownloads.localPathLabel') }}</Label>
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
                  {{ t('settingsDownloads.browse') }}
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
            {{ savingMapping ? t('settingsDownloads.adding') : t('settingsDownloads.addMapping') }}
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
                :aria-label="t('settingsDownloads.deleteMappingAria', { path: m.remote_path })"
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
          <CardTitle class="text-base">{{ t('settingsDownloads.blocklistTitle', { count: blocklist.length }) }}</CardTitle>
          <CardDescription>{{ t('settingsDownloads.blocklistDesc') }}</CardDescription>
        </CardHeader>
        <CardContent>
          <div v-if="blocklist.length === 0" class="text-sm text-muted-foreground">
            {{ t('settingsDownloads.blocklistEmpty') }}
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
                :aria-label="t('settingsDownloads.removeBlocklistEntryAria', { title: b.release_title })"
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
            {{ t('common.cancel') }}
          </Button>
          <Button
            size="sm"
            variant="destructive"
            class="min-h-10 sm:min-h-9"
            :disabled="confirmBusy"
            @click="executeConfirm"
          >
            {{ confirmBusy ? t('settingsDownloads.working') : confirmDialog.confirmLabel }}
          </Button>
        </div>
      </Card>
    </div>
  </div>
</template>

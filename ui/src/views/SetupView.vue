<script setup lang="ts">
import {
  ArchiveRestore,
  ArrowLeft,
  ArrowRight,
  Check,
  CircleCheck,
  Clapperboard,
  Download,
  ExternalLink,
  FolderPlus,
  KeyRound,
  Layers,
  Plus,
  Radio,
  Rocket,
  Server,
  ShieldPlus,
  Sparkles,
  Trash2,
  Upload,
  Zap,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import FolderBrowser from '@/components/FolderBrowser.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'

type WizardMode = 'quick' | 'full'
type WizardStep = 'metadata' | 'libraries' | 'downloads' | 'indexers' | 'media_servers' | 'finish'
type PreAuthPhase = 'welcome' | 'restore' | 'admin'

interface BackupFileInfo {
  filename: string
  size_bytes: number
  created_at: string
}

interface BackupRestoreSummary {
  schema_version: number
  restored_settings: number
  restored_users: number
  restored_roles: number
  restored_libraries: number
  restored_root_folders: number
  restored_virtual_libraries: number
  restored_quality_profiles: number
  restored_custom_formats: number
  restored_delay_profiles: number
  restored_download_clients: number
  restored_indexers: number
  restored_media_servers: number
  restored_notifications: number
  total_records: number
}

interface SetupRestoreResponse {
  summary: BackupRestoreSummary
  users_restored: boolean
  next: 'login' | 'admin'
}

interface OnboardingState {
  completed: boolean
  mode: WizardMode
  current_step: WizardStep
  checklist_dismissed: boolean
}

interface OnboardingChecklist {
  has_tmdb: boolean
  libraries_count: number
  download_clients_count: number
  indexers_count: number
  media_servers_count: number
  notifications_count: number
}

interface OnboardingResponse {
  state: OnboardingState
  checklist: OnboardingChecklist
}

interface CreatedLibrary {
  id: string
  name: string
  media_type: string
  default_tier: string
  root_folders: { id: string; path: string }[]
}

interface DownloadClientItem {
  id: string
  name: string
  client_type: string
  base_url: string
  enabled: boolean
}

interface IndexerItem {
  id: string
  name: string
  protocol: string
  base_url: string
  enabled: boolean
}

interface MediaServerItem {
  id: string
  name: string
  server_type: string
  base_url: string
  enabled: boolean
}

interface DiscoveredPlexConnection {
  uri: string
  local: boolean
  relay: boolean
  protocol: string
}

interface DiscoveredPlexServer {
  name: string
  machine_id: string
  product_version: string
  owned: boolean
  connections: DiscoveredPlexConnection[]
}

const auth = useAuthStore()
const router = useRouter()

// Top-level state
const preAuthPhase = ref<PreAuthPhase>('welcome')
const mode = ref<WizardMode>('quick')
const currentStep = ref<WizardStep>('metadata')
const error = ref<string | null>(null)
const notice = ref<string | null>(null)
const loadingExisting = ref(false)

// Restore state
const serverBackups = ref<BackupFileInfo[]>([])
const restoreFile = ref<File | null>(null)
const restoring = ref(false)
const restoreResult = ref<SetupRestoreResponse | null>(null)

// Admin creation state
const username = ref('')
const email = ref('')
const password = ref('')
const confirmPassword = ref('')
const submittingAdmin = ref(false)

// Metadata (TMDB) state
const tmdbKey = ref('')
const tmdbAlreadyConfigured = ref(false)
const testingTmdb = ref(false)
const savingTmdb = ref(false)

// Libraries state
const libraries = ref<CreatedLibrary[]>([])
const libName = ref('Movies')
const libType = ref('movies')
const libTier = ref('1080p')
const libPath = ref('')
const showBrowser = ref(false)
const addingLibrary = ref(false)

const mediaTypePresets = [
  { value: 'movies', label: 'Movies', defaultName: 'Movies', defaultTier: '1080p' },
  { value: 'tv', label: 'TV Shows', defaultName: 'TV Shows', defaultTier: '1080p' },
  { value: 'anime', label: 'Anime', defaultName: 'Anime', defaultTier: '1080p' },
  { value: 'music', label: 'Music', defaultName: 'Music', defaultTier: 'Lossless' },
  { value: 'audiobooks', label: 'Audiobooks', defaultName: 'Audiobooks', defaultTier: 'Standard' },
  { value: 'books', label: 'Books', defaultName: 'Books', defaultTier: 'EPUB' },
]

// Download Client state (Full mode)
const downloadClients = ref<DownloadClientItem[]>([])
const dlType = ref('qbittorrent')
const dlName = ref('qBittorrent')
const dlUrl = ref('http://localhost:8080')
const dlUsername = ref('')
const dlSecret = ref('')
const testingDl = ref(false)
const savingDl = ref(false)

const downloadClientPresets = [
  { value: 'qbittorrent', label: 'qBittorrent', defaultName: 'qBittorrent', defaultUrl: 'http://localhost:8080', needsUser: true, secretLabel: 'Password / API Key' },
  { value: 'sabnzbd', label: 'SABnzbd', defaultName: 'SABnzbd', defaultUrl: 'http://localhost:8080', needsUser: false, secretLabel: 'API Key' },
  { value: 'nzbget', label: 'NZBGet', defaultName: 'NZBGet', defaultUrl: 'http://localhost:6789', needsUser: true, secretLabel: 'Password' },
  { value: 'transmission', label: 'Transmission', defaultName: 'Transmission', defaultUrl: 'http://localhost:9091', needsUser: true, secretLabel: 'Password' },
  { value: 'deluge', label: 'Deluge', defaultName: 'Deluge', defaultUrl: 'http://localhost:8112', needsUser: false, secretLabel: 'Web UI Password' },
  { value: 'rtorrent', label: 'rTorrent / ruTorrent', defaultName: 'rTorrent', defaultUrl: 'http://localhost:8080/RPC2', needsUser: true, secretLabel: 'Password' },
]

const selectedDlPreset = computed(
  () => downloadClientPresets.find((p) => p.value === dlType.value) ?? downloadClientPresets[0]!,
)

// Indexers state (Full mode)
const indexers = ref<IndexerItem[]>([])
const indexerTab = ref<'prowlarr' | 'manual'>('prowlarr')
const prowlarrUrl = ref('http://localhost:9696')
const prowlarrApiKey = ref('')
const prowlarrSyncClients = ref(false)
const testingProwlarr = ref(false)
const syncingProwlarr = ref(false)

const idxName = ref('')
const idxProtocol = ref<'torznab' | 'newznab'>('torznab')
const idxUrl = ref('')
const idxApiKey = ref('')
const savingIdx = ref(false)

// Media Server state (Full mode)
const mediaServers = ref<MediaServerItem[]>([])
const msTab = ref<'plex' | 'jellyfin'>('plex')
const plexPinId = ref<number | null>(null)
const plexAuthUrl = ref<string | null>(null)
const plexPolling = ref(false)
const plexDiscoveryToken = ref<string | null>(null)
const plexServers = ref<DiscoveredPlexServer[]>([])
const selectedPlexMachineId = ref('')
const selectedPlexUri = ref('')
const plexManualMode = ref(false)
const plexManualName = ref('Plex')
const plexManualUrl = ref('http://localhost:32400')
const plexManualToken = ref('')
let plexPollTimer: ReturnType<typeof setInterval> | null = null

const jfType = ref<'jellyfin' | 'emby'>('jellyfin')
const jfName = ref('Jellyfin')
const jfUrl = ref('http://localhost:8096')
const jfToken = ref('')
const testingMs = ref(false)
const savingMs = ref(false)

// Finish state
const startBackgroundScan = ref(true)
const finishing = ref(false)

const activeSteps = computed<{ id: WizardStep; label: string; shortLabel: string }[]>(() => {
  if (mode.value === 'full') {
    return [
      { id: 'metadata', label: 'Metadata', shortLabel: 'TMDB' },
      { id: 'libraries', label: 'Libraries', shortLabel: 'Libraries' },
      { id: 'downloads', label: 'Downloads', shortLabel: 'Downloads' },
      { id: 'indexers', label: 'Indexers', shortLabel: 'Indexers' },
      { id: 'media_servers', label: 'Media Server', shortLabel: 'Media' },
      { id: 'finish', label: 'Launch', shortLabel: 'Launch' },
    ]
  }
  return [
    { id: 'metadata', label: 'Metadata', shortLabel: 'TMDB' },
    { id: 'libraries', label: 'Libraries', shortLabel: 'Libraries' },
    { id: 'finish', label: 'Launch', shortLabel: 'Launch' },
  ]
})

const currentStepIndex = computed(() =>
  Math.max(
    0,
    activeSteps.value.findIndex((s) => s.id === currentStep.value),
  ),
)

const isReRun = computed(() => !auth.setupRequired && auth.onboardingCompleted)

function clearMessages() {
  error.value = null
  notice.value = null
}

function stopPlexPolling() {
  if (plexPollTimer) {
    clearInterval(plexPollTimer)
    plexPollTimer = null
  }
  plexPolling.value = false
}

onBeforeUnmount(stopPlexPolling)

async function loadPreAuthBackups() {
  try {
    serverBackups.value = await apiFetch<BackupFileInfo[]>('/api/v1/auth/setup/backups')
  } catch {
    serverBackups.value = []
  }
}

async function loadAuthenticatedWizardState() {
  loadingExisting.value = true
  try {
    const [onboarding, libs, clients, idxs, servers] = await Promise.all([
      apiFetch<OnboardingResponse>('/api/v1/auth/onboarding').catch(() => null),
      apiFetch<CreatedLibrary[]>('/api/v1/libraries').catch(() => []),
      apiFetch<DownloadClientItem[]>('/api/v1/downloads/clients').catch(() => []),
      apiFetch<IndexerItem[]>('/api/v1/indexers').catch(() => []),
      apiFetch<MediaServerItem[]>('/api/v1/media-servers').catch(() => []),
    ])
    libraries.value = libs
    downloadClients.value = clients
    indexers.value = idxs
    mediaServers.value = servers

    if (onboarding) {
      tmdbAlreadyConfigured.value = onboarding.checklist.has_tmdb
      mode.value = onboarding.state.mode === 'full' ? 'full' : 'quick'
      // If re-running a completed wizard from Settings, start cleanly at Metadata.
      if (onboarding.state.completed) {
        currentStep.value = 'metadata'
      } else {
        const validIds = activeSteps.value.map((s) => s.id)
        currentStep.value = validIds.includes(onboarding.state.current_step)
          ? onboarding.state.current_step
          : 'metadata'
      }
    }
  } finally {
    loadingExisting.value = false
  }
}

onMounted(async () => {
  if (auth.setupRequired) {
    await loadPreAuthBackups()
  } else if (auth.user) {
    await loadAuthenticatedWizardState()
  }
})

async function persistWizardProgress(nextStep: WizardStep, nextMode: WizardMode = mode.value) {
  currentStep.value = nextStep
  mode.value = nextMode
  clearMessages()
  if (!auth.user || isReRun.value) return
  try {
    await apiFetch('/api/v1/auth/onboarding', {
      method: 'PATCH',
      body: JSON.stringify({ mode: nextMode, current_step: nextStep }),
    })
  } catch {
    // Non-fatal: keep client navigation smooth
  }
}

async function toggleMode(nextMode: WizardMode) {
  if (mode.value === nextMode) return
  const validIds =
    nextMode === 'full'
      ? (['metadata', 'libraries', 'downloads', 'indexers', 'media_servers', 'finish'] as WizardStep[])
      : (['metadata', 'libraries', 'finish'] as WizardStep[])
  const nextStep = validIds.includes(currentStep.value) ? currentStep.value : 'finish'
  await persistWizardProgress(nextStep, nextMode)
}

async function goNext() {
  const next = activeSteps.value[currentStepIndex.value + 1]
  if (next) {
    await persistWizardProgress(next.id)
  }
}

async function goBack() {
  const prev = activeSteps.value[currentStepIndex.value - 1]
  if (prev) {
    await persistWizardProgress(prev.id)
  }
}

// --- Pre-auth Restore ---
function onBackupFileChange(ev: Event) {
  const target = ev.target as HTMLInputElement
  restoreFile.value = target.files?.[0] ?? null
  clearMessages()
}

async function restoreFromUpload() {
  if (!restoreFile.value) return
  clearMessages()
  restoring.value = true
  try {
    const text = await restoreFile.value.text()
    const res = await apiFetch<SetupRestoreResponse>('/api/v1/auth/setup/restore', {
      method: 'POST',
      body: text,
    })
    restoreResult.value = res
    await auth.refreshStatus()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to restore backup file'
  } finally {
    restoring.value = false
  }
}

async function restoreFromServerFile(filename: string) {
  clearMessages()
  restoring.value = true
  try {
    const res = await apiFetch<SetupRestoreResponse>(
      `/api/v1/auth/setup/restore?filename=${encodeURIComponent(filename)}`,
      { method: 'POST' },
    )
    restoreResult.value = res
    await auth.refreshStatus()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to restore server backup'
  } finally {
    restoring.value = false
  }
}

async function continueAfterRestore() {
  if (restoreResult.value?.users_restored) {
    await auth.refreshStatus()
    await router.replace({ name: 'login' })
  } else {
    notice.value = 'Settings restored! Create your local administrator account to finish.'
    restoreResult.value = null
    preAuthPhase.value = 'admin'
  }
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}

// --- Step 1: Admin ---
async function submitAdmin() {
  clearMessages()
  if (password.value !== confirmPassword.value) {
    error.value = 'Passwords do not match'
    return
  }
  submittingAdmin.value = true
  try {
    await auth.setup(username.value, email.value, password.value, mode.value)
    await loadAuthenticatedWizardState()
    currentStep.value = 'metadata'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to create admin account'
  } finally {
    submittingAdmin.value = false
  }
}

// --- Step: Metadata (TMDB) ---
async function testTmdb() {
  clearMessages()
  testingTmdb.value = true
  try {
    await apiFetch('/api/v1/settings/metadata/tmdb/test', {
      method: 'POST',
      body: JSON.stringify({ api_key: tmdbKey.value.trim() }),
    })
    notice.value = 'TMDB API key verified!'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'TMDB test failed'
  } finally {
    testingTmdb.value = false
  }
}

async function saveTmdbAndContinue() {
  clearMessages()
  if (tmdbKey.value.trim()) {
    savingTmdb.value = true
    try {
      await apiFetch('/api/v1/settings/metadata', {
        method: 'PUT',
        body: JSON.stringify({ tmdb_api_key: tmdbKey.value.trim() }),
      })
      tmdbAlreadyConfigured.value = true
      tmdbKey.value = ''
    } catch (err) {
      error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save TMDB key'
      return
    } finally {
      savingTmdb.value = false
    }
  }
  await goNext()
}

// --- Step: Libraries ---
function onTypeChange() {
  const preset = mediaTypePresets.find((p) => p.value === libType.value)
  if (preset) {
    libName.value = preset.defaultName
    libTier.value = preset.defaultTier
  }
}

function applyQuickPreset(preset: { value: string; name: string; tier: string }) {
  libType.value = preset.value
  libName.value = preset.name
  libTier.value = preset.tier
}

async function addLibrary() {
  clearMessages()
  if (!libName.value.trim()) return
  addingLibrary.value = true
  try {
    const created = await apiFetch<CreatedLibrary>('/api/v1/libraries', {
      method: 'POST',
      body: JSON.stringify({
        name: libName.value.trim(),
        media_type: libType.value,
        default_tier: libTier.value.trim() || '1080p',
        root_paths: libPath.value.trim() ? [libPath.value.trim()] : [],
      }),
    })
    libraries.value.push(created)
    libPath.value = ''
    showBrowser.value = false
    notice.value = `Added library "${created.name}".`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add library'
  } finally {
    addingLibrary.value = false
  }
}

async function removeLibrary(id: string) {
  clearMessages()
  try {
    await apiFetch(`/api/v1/libraries/${id}`, { method: 'DELETE' })
    libraries.value = libraries.value.filter((l) => l.id !== id)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove library'
  }
}

// --- Step: Download Client ---
function onDlTypeChange() {
  const preset = selectedDlPreset.value
  dlName.value = preset.defaultName
  dlUrl.value = preset.defaultUrl
  dlUsername.value = ''
  dlSecret.value = ''
}

async function testDownloadClient() {
  clearMessages()
  testingDl.value = true
  try {
    const res = await apiFetch<{ ok: boolean; message: string }>('/api/v1/downloads/clients/test', {
      method: 'POST',
      body: JSON.stringify({
        client_type: dlType.value,
        base_url: dlUrl.value.trim(),
        username: dlUsername.value.trim() || null,
        secret: dlSecret.value || null,
      }),
    })
    if (res.ok) {
      notice.value = res.message || 'Download client connection verified!'
    } else {
      error.value = res.message || 'Connection test failed'
    }
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Download client test failed'
  } finally {
    testingDl.value = false
  }
}

async function addDownloadClient() {
  clearMessages()
  if (!dlName.value.trim() || !dlUrl.value.trim()) return
  savingDl.value = true
  try {
    const created = await apiFetch<DownloadClientItem>('/api/v1/downloads/clients', {
      method: 'POST',
      body: JSON.stringify({
        name: dlName.value.trim(),
        client_type: dlType.value,
        base_url: dlUrl.value.trim(),
        username: dlUsername.value.trim() || null,
        secret: dlSecret.value || null,
      }),
    })
    downloadClients.value.push(created)
    dlSecret.value = ''
    notice.value = `Added download client "${created.name}".`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add download client'
  } finally {
    savingDl.value = false
  }
}

async function removeDownloadClient(id: string) {
  clearMessages()
  try {
    await apiFetch(`/api/v1/downloads/clients/${id}`, { method: 'DELETE' })
    downloadClients.value = downloadClients.value.filter((c) => c.id !== id)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove download client'
  }
}

// --- Step: Indexers (Prowlarr + Manual) ---
async function testProwlarr() {
  clearMessages()
  testingProwlarr.value = true
  try {
    const res = await apiFetch<{ ok: boolean; message: string; indexers_count: number }>(
      '/api/v1/indexers/prowlarr/test',
      {
        method: 'POST',
        body: JSON.stringify({
          base_url: prowlarrUrl.value.trim(),
          api_key: prowlarrApiKey.value.trim(),
        }),
      },
    )
    if (res.ok) {
      notice.value = res.message || `Connected to Prowlarr (${res.indexers_count} indexers found).`
    } else {
      error.value = res.message || 'Prowlarr test failed'
    }
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Prowlarr test failed'
  } finally {
    testingProwlarr.value = false
  }
}

async function saveAndSyncProwlarr() {
  clearMessages()
  if (!prowlarrUrl.value.trim() || !prowlarrApiKey.value.trim()) return
  syncingProwlarr.value = true
  try {
    await apiFetch('/api/v1/indexers/prowlarr/config', {
      method: 'PUT',
      body: JSON.stringify({
        base_url: prowlarrUrl.value.trim(),
        api_key: prowlarrApiKey.value.trim(),
        sync_indexers: true,
        sync_download_clients: prowlarrSyncClients.value,
      }),
    })
    const syncRes = await apiFetch<{
      indexers_created: number
      indexers_updated: number
      clients_created?: number
    }>('/api/v1/indexers/prowlarr/sync', {
      method: 'POST',
      body: JSON.stringify({
        sync_indexers: true,
        sync_download_clients: prowlarrSyncClients.value,
      }),
    })
    indexers.value = await apiFetch<IndexerItem[]>('/api/v1/indexers').catch(() => indexers.value)
    if (prowlarrSyncClients.value) {
      downloadClients.value = await apiFetch<DownloadClientItem[]>('/api/v1/downloads/clients').catch(
        () => downloadClients.value,
      )
    }
    notice.value = `Synced ${syncRes.indexers_created + syncRes.indexers_updated} indexer(s) from Prowlarr.`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Prowlarr sync failed'
  } finally {
    syncingProwlarr.value = false
  }
}

async function addManualIndexer() {
  clearMessages()
  if (!idxName.value.trim() || !idxUrl.value.trim()) return
  savingIdx.value = true
  try {
    const created = await apiFetch<IndexerItem>('/api/v1/indexers', {
      method: 'POST',
      body: JSON.stringify({
        name: idxName.value.trim(),
        protocol: idxProtocol.value,
        base_url: idxUrl.value.trim(),
        api_key: idxApiKey.value.trim() || null,
      }),
    })
    indexers.value.push(created)
    idxName.value = ''
    idxUrl.value = ''
    idxApiKey.value = ''
    notice.value = `Added indexer "${created.name}".`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add indexer'
  } finally {
    savingIdx.value = false
  }
}

async function removeIndexer(id: string) {
  clearMessages()
  try {
    await apiFetch(`/api/v1/indexers/${id}`, { method: 'DELETE' })
    indexers.value = indexers.value.filter((i) => i.id !== id)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove indexer'
  }
}

// --- Step: Media Server ---
const selectedPlexServer = computed(
  () => plexServers.value.find((s) => s.machine_id === selectedPlexMachineId.value) ?? null,
)

function onSelectPlexServer() {
  const srv = selectedPlexServer.value
  if (srv && srv.connections.length > 0) {
    const preferred =
      srv.connections.find((c) => c.local && !c.relay) ??
      srv.connections.find((c) => !c.relay) ??
      srv.connections[0]!
    selectedPlexUri.value = preferred.uri
  } else {
    selectedPlexUri.value = ''
  }
}

async function startPlexDiscovery() {
  clearMessages()
  stopPlexPolling()
  try {
    const pin = await apiFetch<{ pin_id: number; code: string; auth_url: string }>(
      '/api/v1/media-servers/plex/pin',
      { method: 'POST' },
    )
    plexPinId.value = pin.pin_id
    plexAuthUrl.value = pin.auth_url
    window.open(pin.auth_url, '_blank', 'noopener,noreferrer')
    plexPolling.value = true
    plexPollTimer = setInterval(async () => {
      if (!plexPinId.value) return
      try {
        const res = await apiFetch<
          | { status: 'pending' }
          | { status: 'authenticated'; discovery_token: string; servers: DiscoveredPlexServer[] }
        >(`/api/v1/media-servers/plex/pin/${plexPinId.value}`)
        if (res.status === 'authenticated') {
          stopPlexPolling()
          plexDiscoveryToken.value = res.discovery_token
          plexServers.value = res.servers
          if (res.servers.length > 0) {
            selectedPlexMachineId.value = res.servers[0]!.machine_id
            onSelectPlexServer()
            notice.value = `Found ${res.servers.length} Plex server(s). Choose one below to connect.`
          } else {
            error.value = 'Signed in to Plex.tv, but no Plex servers were found on this account.'
          }
        }
      } catch {
        stopPlexPolling()
      }
    }, 2000)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to start Plex sign-in'
  }
}

async function saveDiscoveredPlex() {
  const srv = selectedPlexServer.value
  if (!srv || !selectedPlexUri.value || !plexDiscoveryToken.value) return
  clearMessages()
  savingMs.value = true
  try {
    const created = await apiFetch<MediaServerItem>('/api/v1/media-servers', {
      method: 'POST',
      body: JSON.stringify({
        name: srv.name,
        server_type: 'plex',
        base_url: selectedPlexUri.value,
        plex_discovery_token: plexDiscoveryToken.value,
        plex_machine_id: srv.machine_id,
      }),
    })
    mediaServers.value.push(created)
    plexDiscoveryToken.value = null
    plexServers.value = []
    notice.value = `Connected Plex server "${created.name}".`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to connect Plex server'
  } finally {
    savingMs.value = false
  }
}

async function saveManualPlex() {
  if (!plexManualName.value.trim() || !plexManualUrl.value.trim()) return
  clearMessages()
  savingMs.value = true
  try {
    const created = await apiFetch<MediaServerItem>('/api/v1/media-servers', {
      method: 'POST',
      body: JSON.stringify({
        name: plexManualName.value.trim(),
        server_type: 'plex',
        base_url: plexManualUrl.value.trim(),
        api_token: plexManualToken.value.trim() || null,
      }),
    })
    mediaServers.value.push(created)
    plexManualToken.value = ''
    notice.value = `Connected Plex server "${created.name}".`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add Plex server'
  } finally {
    savingMs.value = false
  }
}

async function testJellyfinEmby() {
  clearMessages()
  testingMs.value = true
  try {
    const res = await apiFetch<{
      server_name: string
      server_version: string
      libraries: { id: string; name: string }[]
    }>('/api/v1/media-servers/test', {
      method: 'POST',
      body: JSON.stringify({
        server_type: jfType.value,
        base_url: jfUrl.value.trim(),
        api_token: jfToken.value.trim() || null,
      }),
    })
    notice.value = `Connected to ${res.server_name} (v${res.server_version}) — ${res.libraries.length} library section(s) found.`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Media server test failed'
  } finally {
    testingMs.value = false
  }
}

async function saveJellyfinEmby() {
  if (!jfName.value.trim() || !jfUrl.value.trim()) return
  clearMessages()
  savingMs.value = true
  try {
    const created = await apiFetch<MediaServerItem>('/api/v1/media-servers', {
      method: 'POST',
      body: JSON.stringify({
        name: jfName.value.trim(),
        server_type: jfType.value,
        base_url: jfUrl.value.trim(),
        api_token: jfToken.value.trim() || null,
      }),
    })
    mediaServers.value.push(created)
    jfToken.value = ''
    notice.value = `Connected ${jfType.value === 'emby' ? 'Emby' : 'Jellyfin'} server "${created.name}".`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to add media server'
  } finally {
    savingMs.value = false
  }
}

async function removeMediaServer(id: string) {
  clearMessages()
  try {
    await apiFetch(`/api/v1/media-servers/${id}`, { method: 'DELETE' })
    mediaServers.value = mediaServers.value.filter((m) => m.id !== id)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove media server'
  }
}

// --- Finish & Skip ---
async function completeWizard(triggerScan: boolean) {
  finishing.value = true
  clearMessages()
  try {
    await apiFetch('/api/v1/auth/onboarding', {
      method: 'PATCH',
      body: JSON.stringify({ completed: true, current_step: 'finish' }),
    })
    auth.setOnboardingCompleted(true)
    if (triggerScan && libraries.value.length > 0) {
      // Fire-and-forget read-only scan; live SSE progress renders on the Dashboard.
      void apiFetch('/api/v1/libraries/scan-all', { method: 'POST' }).catch(() => {})
    }
    await router.replace({ name: 'home' })
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to complete setup'
  } finally {
    finishing.value = false
  }
}
</script>

<template>
  <div class="flex min-h-dvh flex-col items-center justify-center p-4 sm:p-6">
    <div class="w-full max-w-2xl space-y-6">
      <!-- Top Header -->
      <div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div class="flex items-center gap-3">
          <div class="flex size-10 shrink-0 items-center justify-center rounded-lg border bg-card shadow-xs">
            <Clapperboard class="size-5 text-foreground" />
          </div>
          <div class="min-w-0">
            <h1 class="text-xl font-semibold tracking-tight">Marquee Setup</h1>
            <p v-if="auth.setupRequired" class="text-xs text-muted-foreground">
              {{
                preAuthPhase === 'welcome'
                  ? 'Choose how you want to get started'
                  : preAuthPhase === 'restore'
                    ? 'Restore from an existing backup'
                    : 'Create your administrator account'
              }}
            </p>
            <p v-else class="text-xs text-muted-foreground">
              {{ mode === 'full' ? 'Full Setup' : 'Quick Setup' }} · Step
              {{ currentStepIndex + 1 }} of {{ activeSteps.length }}
            </p>
          </div>
        </div>

        <div v-if="!auth.setupRequired" class="flex flex-wrap items-center gap-2">
          <Button
            variant="ghost"
            size="sm"
            class="h-9 text-xs sm:h-8"
            @click="toggleMode(mode === 'quick' ? 'full' : 'quick')"
          >
            Switch to {{ mode === 'quick' ? 'Full Setup' : 'Quick Setup' }}
          </Button>
          <Button
            variant="outline"
            size="sm"
            class="h-9 text-xs sm:h-8"
            :disabled="finishing"
            @click="completeWizard(false)"
          >
            {{ isReRun ? 'Back to Dashboard' : 'Skip Setup' }}
          </Button>
        </div>
      </div>

      <!-- Authenticated Stepper Bar -->
      <div
        v-if="!auth.setupRequired"
        class="flex items-center gap-1.5 overflow-x-auto pb-1"
        aria-label="Setup steps"
      >
        <button
          v-for="(s, idx) in activeSteps"
          :key="s.id"
          type="button"
          class="flex min-h-9 shrink-0 items-center gap-1.5 rounded-md border px-2.5 py-1.5 text-xs font-medium transition-colors sm:min-h-8"
          :class="
            s.id === currentStep
              ? 'border-primary bg-primary/10 text-primary'
              : idx < currentStepIndex
                ? 'border-border bg-card text-foreground hover:bg-accent'
                : 'border-transparent bg-muted/50 text-muted-foreground hover:bg-muted'
          "
          @click="persistWizardProgress(s.id)"
        >
          <span
            class="flex size-4 items-center justify-center rounded-full text-[10px]"
            :class="
              idx < currentStepIndex
                ? 'bg-emerald-500/20 text-emerald-400'
                : s.id === currentStep
                  ? 'bg-primary text-primary-foreground'
                  : 'bg-muted-foreground/20'
            "
          >
            <Check v-if="idx < currentStepIndex" class="size-2.5" />
            <span v-else>{{ idx + 1 }}</span>
          </span>
          <span class="hidden sm:inline">{{ s.label }}</span>
          <span class="sm:hidden">{{ s.shortLabel }}</span>
        </button>
      </div>

      <!-- Feedback Banners -->
      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2.5 text-sm text-destructive"
      >
        {{ error }}
      </div>
      <div
        v-if="notice"
        class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2.5 text-sm text-emerald-300"
      >
        <CircleCheck class="size-4 shrink-0" />
        <span>{{ notice }}</span>
      </div>

      <!-- ==================== PRE-AUTH PHASE 0: WELCOME ==================== -->
      <div v-if="auth.setupRequired && preAuthPhase === 'welcome'" class="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <button
          type="button"
          class="group flex flex-col items-start rounded-xl border bg-card p-6 text-left shadow-xs transition-colors hover:border-primary/60 hover:bg-accent/30"
          @click="preAuthPhase = 'admin'; clearMessages()"
        >
          <div class="mb-4 flex size-11 items-center justify-center rounded-lg border bg-primary/10 text-primary">
            <Sparkles class="size-5" />
          </div>
          <h2 class="text-base font-semibold">New Installation</h2>
          <p class="mt-1.5 text-sm text-muted-foreground">
            Create your administrator account and set up Marquee fresh with Quick or Full setup.
          </p>
          <span class="mt-4 inline-flex items-center gap-1.5 text-xs font-medium text-primary">
            Get started
            <ArrowRight class="size-3.5 transition-transform group-hover:translate-x-0.5" />
          </span>
        </button>

        <button
          type="button"
          class="group flex flex-col items-start rounded-xl border bg-card p-6 text-left shadow-xs transition-colors hover:border-primary/60 hover:bg-accent/30"
          @click="preAuthPhase = 'restore'; clearMessages()"
        >
          <div class="mb-4 flex size-11 items-center justify-center rounded-lg border bg-muted text-foreground">
            <ArchiveRestore class="size-5" />
          </div>
          <h2 class="text-base font-semibold">Restore from Backup</h2>
          <p class="mt-1.5 text-sm text-muted-foreground">
            Restore settings, users, libraries, download clients, indexers, and media servers from a
            Marquee backup file.
          </p>
          <span class="mt-4 inline-flex items-center gap-1.5 text-xs font-medium text-foreground">
            Restore backup
            <ArrowRight class="size-3.5 transition-transform group-hover:translate-x-0.5" />
          </span>
        </button>
      </div>

      <!-- ==================== PRE-AUTH: RESTORE FROM BACKUP ==================== -->
      <Card v-else-if="auth.setupRequired && preAuthPhase === 'restore'">
        <CardHeader class="flex flex-col gap-3 space-y-0 sm:flex-row sm:items-center sm:justify-between">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex items-center gap-2">
              <ArchiveRestore class="size-4" />
              Restore from Backup
            </CardTitle>
            <CardDescription>
              Upload a <code class="font-mono text-xs">marquee-backup-*.json</code> bundle or select
              one from <code class="font-mono text-xs">$CONFIG_DIR/backups/</code>.
            </CardDescription>
          </div>
          <Button
            v-if="!restoreResult"
            variant="ghost"
            size="sm"
            class="h-9 shrink-0 sm:h-8"
            @click="preAuthPhase = 'welcome'; clearMessages()"
          >
            <ArrowLeft class="size-3.5" />
            Back
          </Button>
        </CardHeader>
        <CardContent class="space-y-5">
          <!-- Restore Success Summary -->
          <div v-if="restoreResult" class="space-y-4">
            <div class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 p-4 text-sm text-emerald-300">
              <div class="flex items-center gap-2 font-medium">
                <CircleCheck class="size-4 shrink-0" />
                Backup restored successfully ({{ restoreResult.summary.total_records }} records)
              </div>
              <div class="mt-3 grid grid-cols-2 gap-2 text-xs text-foreground/90 sm:grid-cols-3">
                <div>Settings: <strong>{{ restoreResult.summary.restored_settings }}</strong></div>
                <div>Users: <strong>{{ restoreResult.summary.restored_users }}</strong></div>
                <div>Libraries: <strong>{{ restoreResult.summary.restored_libraries }}</strong></div>
                <div>Download Clients: <strong>{{ restoreResult.summary.restored_download_clients }}</strong></div>
                <div>Indexers: <strong>{{ restoreResult.summary.restored_indexers }}</strong></div>
                <div>Media Servers: <strong>{{ restoreResult.summary.restored_media_servers }}</strong></div>
              </div>
            </div>

            <Button class="h-10 w-full sm:h-9" @click="continueAfterRestore">
              {{
                restoreResult.users_restored
                  ? 'Continue to Sign In'
                  : 'Create Administrator Account'
              }}
              <ArrowRight class="size-4" />
            </Button>
          </div>

          <!-- Upload & Server Backup Picker -->
          <template v-else>
            <div class="space-y-2">
              <Label for="backup-upload">Upload Backup File (.json)</Label>
              <div class="flex flex-col gap-2 sm:flex-row">
                <input
                  id="backup-upload"
                  type="file"
                  accept=".json,application/json"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-3 py-2 text-base file:mr-3 file:rounded file:border-0 file:bg-muted file:px-2 file:py-0.5 file:text-xs file:font-medium sm:h-9 sm:text-sm"
                  @change="onBackupFileChange"
                />
                <Button
                  class="h-10 shrink-0 sm:h-9"
                  :disabled="!restoreFile || restoring"
                  @click="restoreFromUpload"
                >
                  <Upload class="size-4" />
                  {{ restoring ? 'Restoring…' : 'Restore File' }}
                </Button>
              </div>
              <p class="text-xs text-muted-foreground">
                Encrypted secrets in the backup require the same
                <code class="font-mono">MARQUEE_SECRET_KEY</code> (or
                <code class="font-mono">$CONFIG_DIR/secret.key</code>) as the original instance.
              </p>
            </div>

            <div v-if="serverBackups.length > 0" class="space-y-2 border-t pt-4">
              <Label>Backups Found in <code class="font-mono text-xs">$CONFIG_DIR/backups/</code></Label>
              <div class="divide-y rounded-md border">
                <div
                  v-for="b in serverBackups"
                  :key="b.filename"
                  class="flex flex-col gap-2 p-3 sm:flex-row sm:items-center sm:justify-between"
                >
                  <div class="min-w-0 flex-1">
                    <div class="break-all font-mono text-xs font-medium">{{ b.filename }}</div>
                    <div class="text-xs text-muted-foreground">
                      {{ formatBytes(b.size_bytes) }} · {{ new Date(b.created_at).toLocaleString() }}
                    </div>
                  </div>
                  <Button
                    size="sm"
                    variant="outline"
                    class="h-9 shrink-0 sm:h-8"
                    :disabled="restoring"
                    @click="restoreFromServerFile(b.filename)"
                  >
                    Restore
                  </Button>
                </div>
              </div>
            </div>
          </template>
        </CardContent>
      </Card>

      <!-- ==================== PRE-AUTH: ADMIN ACCOUNT + MODE ==================== -->
      <Card v-else-if="auth.setupRequired && preAuthPhase === 'admin'">
        <CardHeader class="flex flex-col gap-3 space-y-0 sm:flex-row sm:items-center sm:justify-between">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex items-center gap-2">
              <ShieldPlus class="size-4" />
              Create Administrator Account
            </CardTitle>
            <CardDescription>
              Create your local admin account to secure Marquee. You can configure OIDC, Plex,
              Jellyfin, or Forward-Auth afterwards in Settings.
            </CardDescription>
          </div>
          <Button
            variant="ghost"
            size="sm"
            class="h-9 shrink-0 sm:h-8"
            @click="preAuthPhase = 'welcome'; clearMessages()"
          >
            <ArrowLeft class="size-3.5" />
            Back
          </Button>
        </CardHeader>
        <CardContent>
          <form class="space-y-4" @submit.prevent="submitAdmin">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label for="setup-username">Username</Label>
                <Input
                  id="setup-username"
                  v-model="username"
                  class="text-base sm:text-sm"
                  placeholder="admin"
                  required
                />
              </div>
              <div class="space-y-1.5">
                <Label for="setup-email">
                  Email <span class="text-muted-foreground">(optional)</span>
                </Label>
                <Input
                  id="setup-email"
                  v-model="email"
                  type="email"
                  class="text-base sm:text-sm"
                  placeholder="admin@example.com"
                />
              </div>
            </div>

            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label for="setup-password">Password</Label>
                <Input
                  id="setup-password"
                  v-model="password"
                  type="password"
                  class="text-base sm:text-sm"
                  placeholder="Min 8 characters"
                  minlength="8"
                  required
                />
              </div>
              <div class="space-y-1.5">
                <Label for="setup-confirm">Confirm Password</Label>
                <Input
                  id="setup-confirm"
                  v-model="confirmPassword"
                  type="password"
                  class="text-base sm:text-sm"
                  minlength="8"
                  required
                />
              </div>
            </div>

            <!-- Quick vs Full Setup Mode Picker -->
            <div class="space-y-2 border-t pt-4">
              <Label>Setup Experience</Label>
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <button
                  type="button"
                  class="flex items-start gap-3 rounded-lg border p-3.5 text-left transition-colors"
                  :class="
                    mode === 'quick'
                      ? 'border-primary bg-primary/10'
                      : 'border-border bg-card hover:bg-accent/40'
                  "
                  @click="mode = 'quick'"
                >
                  <Zap class="mt-0.5 size-4 shrink-0 text-primary" />
                  <div class="min-w-0">
                    <div class="flex flex-wrap items-center gap-1.5 text-sm font-medium">
                      Quick Setup
                      <Badge variant="secondary" class="text-[10px]">Recommended</Badge>
                    </div>
                    <p class="mt-0.5 text-xs text-muted-foreground">
                      TMDB + Libraries (~1 min). Configure downloads &amp; indexers later.
                    </p>
                  </div>
                </button>

                <button
                  type="button"
                  class="flex items-start gap-3 rounded-lg border p-3.5 text-left transition-colors"
                  :class="
                    mode === 'full'
                      ? 'border-primary bg-primary/10'
                      : 'border-border bg-card hover:bg-accent/40'
                  "
                  @click="mode = 'full'"
                >
                  <Layers class="mt-0.5 size-4 shrink-0 text-primary" />
                  <div class="min-w-0">
                    <div class="text-sm font-medium">Full Setup</div>
                    <p class="mt-0.5 text-xs text-muted-foreground">
                      Also connect Download Client, Indexers (Prowlarr), and Media Server.
                    </p>
                  </div>
                </button>
              </div>
            </div>

            <Button type="submit" class="h-10 w-full sm:h-9" :disabled="submittingAdmin">
              {{ submittingAdmin ? 'Creating Admin…' : 'Create Admin & Continue' }}
              <ArrowRight class="size-4" />
            </Button>
          </form>
        </CardContent>
      </Card>

      <!-- ==================== AUTHENTICATED WIZARD STEPS ==================== -->
      <template v-else-if="!loadingExisting">
        <!-- STEP: METADATA (TMDB) -->
        <Card v-if="currentStep === 'metadata'">
          <CardHeader>
            <CardTitle class="flex flex-wrap items-center gap-2">
              <KeyRound class="size-4" />
              Metadata Provider (TMDB)
              <Badge v-if="tmdbAlreadyConfigured" variant="secondary" class="text-xs text-emerald-400">
                Configured
              </Badge>
            </CardTitle>
            <CardDescription>
              Optional: add a free TMDB API key (v3 key or v4 Read Access Token) to fetch posters,
              overviews, and unify 1080p/4K versions automatically. TVMaze episode airtimes work out
              of the box with no key.
            </CardDescription>
          </CardHeader>
          <CardContent class="space-y-4">
            <div class="space-y-1.5">
              <Label for="tmdb-key">TMDB API Key / Read Access Token</Label>
              <Input
                id="tmdb-key"
                v-model="tmdbKey"
                type="password"
                class="text-base sm:text-sm"
                :placeholder="
                  tmdbAlreadyConfigured
                    ? 'Already configured — leave blank to keep current key'
                    : 'Paste your TMDB key or skip for now'
                "
              />
              <p class="text-xs text-muted-foreground">
                Stored encrypted at rest. Need one? Grab a free key from
                <a
                  href="https://www.themoviedb.org/settings/api"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="inline-flex items-center gap-0.5 text-primary underline-offset-4 hover:underline"
                >
                  themoviedb.org/settings/api
                  <ExternalLink class="size-3" />
                </a>
              </p>
            </div>

            <div class="flex flex-wrap items-center justify-between gap-2 pt-2">
              <Button variant="ghost" class="h-10 sm:h-9" @click="goNext">Skip for now</Button>
              <div class="flex flex-wrap gap-2">
                <Button
                  variant="outline"
                  class="h-10 sm:h-9"
                  :disabled="(!tmdbKey.trim() && !tmdbAlreadyConfigured) || testingTmdb"
                  @click="testTmdb"
                >
                  {{ testingTmdb ? 'Testing…' : 'Test Key' }}
                </Button>
                <Button class="h-10 sm:h-9" :disabled="savingTmdb" @click="saveTmdbAndContinue">
                  {{ savingTmdb ? 'Saving…' : 'Continue' }}
                  <ArrowRight class="size-4" />
                </Button>
              </div>
            </div>
          </CardContent>
        </Card>

        <!-- STEP: LIBRARIES & ROOT FOLDERS -->
        <Card v-else-if="currentStep === 'libraries'">
          <CardHeader>
            <CardTitle class="flex items-center gap-2">
              <FolderPlus class="size-4" />
              Libraries &amp; Root Folders
            </CardTitle>
            <CardDescription>
              Define your media libraries and point them at your mounted folders. Initial scanning
              is strictly read-only.
            </CardDescription>
          </CardHeader>
          <CardContent class="space-y-4">
            <div v-if="libraries.length > 0" class="divide-y rounded-md border text-sm">
              <div
                v-for="lib in libraries"
                :key="lib.id"
                class="flex items-center justify-between gap-2 px-3 py-2.5"
              >
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-center gap-1.5 font-medium">
                    {{ lib.name }}
                    <Badge variant="secondary" class="text-[10px] uppercase">{{ lib.media_type }}</Badge>
                    <Badge variant="outline" class="text-[10px]">{{ lib.default_tier }}</Badge>
                  </div>
                  <div class="mt-0.5 break-all font-mono text-xs text-muted-foreground">
                    {{ lib.root_folders.map((r) => r.path).join(', ') || 'No folder attached yet' }}
                  </div>
                </div>
                <Button
                  size="icon"
                  variant="ghost"
                  class="size-9 shrink-0"
                  aria-label="Remove library"
                  @click="removeLibrary(lib.id)"
                >
                  <Trash2 class="size-4 text-destructive" />
                </Button>
              </div>
            </div>

            <!-- Quick preset chips -->
            <div class="flex flex-wrap gap-1.5">
              <Button
                v-for="preset in [
                  { value: 'movies', name: 'Movies', tier: '1080p' },
                  { value: 'movies', name: '4K Movies', tier: '4K' },
                  { value: 'tv', name: 'TV Shows', tier: '1080p' },
                  { value: 'anime', name: 'Anime', tier: '1080p' },
                ]"
                :key="preset.name"
                type="button"
                size="sm"
                variant="outline"
                class="h-8 text-xs"
                @click="applyQuickPreset(preset)"
              >
                {{ preset.name }}
              </Button>
            </div>

            <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
              <div class="space-y-1">
                <Label for="lib-type">Type</Label>
                <select
                  id="lib-type"
                  v-model="libType"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-2.5 text-base sm:h-9 sm:text-sm"
                  @change="onTypeChange"
                >
                  <option v-for="p in mediaTypePresets" :key="p.value" :value="p.value">
                    {{ p.label }}
                  </option>
                </select>
              </div>
              <div class="space-y-1">
                <Label for="lib-name">Library Name</Label>
                <Input
                  id="lib-name"
                  v-model="libName"
                  class="text-base sm:text-sm"
                  placeholder="e.g. 4K Movies"
                />
              </div>
              <div class="space-y-1 sm:col-span-2 lg:col-span-1">
                <Label for="lib-tier">Default Tier</Label>
                <Input
                  id="lib-tier"
                  v-model="libTier"
                  class="text-base sm:text-sm"
                  placeholder="1080p / 4K / Lossless"
                />
              </div>
            </div>

            <div class="space-y-1.5">
              <Label for="lib-path">Root Folder Path</Label>
              <div class="flex flex-col gap-2 sm:flex-row">
                <Input
                  id="lib-path"
                  v-model="libPath"
                  placeholder="/data/media/movies"
                  class="font-mono text-base sm:text-sm"
                />
                <div class="flex gap-2">
                  <Button
                    type="button"
                    variant="outline"
                    class="h-10 flex-1 sm:h-9 sm:flex-none"
                    @click="showBrowser = !showBrowser"
                  >
                    Browse
                  </Button>
                  <Button
                    type="button"
                    class="h-10 flex-1 sm:h-9 sm:flex-none"
                    :disabled="addingLibrary || !libName.trim()"
                    @click="addLibrary"
                  >
                    <Plus class="size-4" />
                    Add
                  </Button>
                </div>
              </div>
            </div>

            <FolderBrowser
              v-if="showBrowser"
              :initial-path="libPath || '/'"
              @select="(p) => { libPath = p; showBrowser = false }"
              @cancel="showBrowser = false"
            />

            <div class="flex flex-wrap items-center justify-between gap-2 pt-2">
              <Button variant="ghost" class="h-10 sm:h-9" @click="goBack">
                <ArrowLeft class="size-4" />
                Back
              </Button>
              <Button class="h-10 sm:h-9" @click="goNext">
                Continue
                <ArrowRight class="size-4" />
              </Button>
            </div>
          </CardContent>
        </Card>

        <!-- STEP: DOWNLOAD CLIENT (FULL MODE) -->
        <Card v-else-if="currentStep === 'downloads'">
          <CardHeader>
            <CardTitle class="flex items-center gap-2">
              <Download class="size-4" />
              Download Client
            </CardTitle>
            <CardDescription>
              Connect your primary torrent or Usenet client so Marquee can send grabs and import
              completed downloads automatically.
            </CardDescription>
          </CardHeader>
          <CardContent class="space-y-4">
            <div v-if="downloadClients.length > 0" class="divide-y rounded-md border text-sm">
              <div
                v-for="c in downloadClients"
                :key="c.id"
                class="flex items-center justify-between gap-2 px-3 py-2.5"
              >
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-center gap-1.5 font-medium">
                    {{ c.name }}
                    <Badge variant="secondary" class="text-[10px] uppercase">{{ c.client_type }}</Badge>
                  </div>
                  <div class="break-all font-mono text-xs text-muted-foreground">{{ c.base_url }}</div>
                </div>
                <Button
                  size="icon"
                  variant="ghost"
                  class="size-9 shrink-0"
                  aria-label="Remove download client"
                  @click="removeDownloadClient(c.id)"
                >
                  <Trash2 class="size-4 text-destructive" />
                </Button>
              </div>
            </div>

            <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div class="space-y-1">
                <Label for="dl-type">Client Type</Label>
                <select
                  id="dl-type"
                  v-model="dlType"
                  class="flex h-10 w-full rounded-md border border-input bg-background px-2.5 text-base sm:h-9 sm:text-sm"
                  @change="onDlTypeChange"
                >
                  <option v-for="p in downloadClientPresets" :key="p.value" :value="p.value">
                    {{ p.label }}
                  </option>
                </select>
              </div>
              <div class="space-y-1">
                <Label for="dl-name">Display Name</Label>
                <Input id="dl-name" v-model="dlName" class="text-base sm:text-sm" />
              </div>
            </div>

            <div class="space-y-1">
              <Label for="dl-url">Base URL</Label>
              <Input
                id="dl-url"
                v-model="dlUrl"
                class="font-mono text-base sm:text-sm"
                placeholder="http://qbittorrent:8080"
              />
            </div>

            <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div v-if="selectedDlPreset.needsUser" class="space-y-1">
                <Label for="dl-user">Username</Label>
                <Input id="dl-user" v-model="dlUsername" class="text-base sm:text-sm" placeholder="admin" />
              </div>
              <div class="space-y-1" :class="selectedDlPreset.needsUser ? '' : 'sm:col-span-2'">
                <Label for="dl-secret">{{ selectedDlPreset.secretLabel }}</Label>
                <Input
                  id="dl-secret"
                  v-model="dlSecret"
                  type="password"
                  class="text-base sm:text-sm"
                  placeholder="Optional if auth is disabled"
                />
              </div>
            </div>

            <div class="flex flex-wrap gap-2">
              <Button
                variant="outline"
                class="h-10 sm:h-9"
                :disabled="!dlUrl.trim() || testingDl"
                @click="testDownloadClient"
              >
                {{ testingDl ? 'Testing…' : 'Test Connection' }}
              </Button>
              <Button
                variant="secondary"
                class="h-10 sm:h-9"
                :disabled="!dlName.trim() || !dlUrl.trim() || savingDl"
                @click="addDownloadClient"
              >
                <Plus class="size-4" />
                {{ savingDl ? 'Adding…' : 'Add Client' }}
              </Button>
            </div>

            <div class="flex flex-wrap items-center justify-between gap-2 border-t pt-4">
              <Button variant="ghost" class="h-10 sm:h-9" @click="goBack">
                <ArrowLeft class="size-4" />
                Back
              </Button>
              <Button class="h-10 sm:h-9" @click="goNext">
                {{ downloadClients.length > 0 ? 'Continue' : 'Skip for now' }}
                <ArrowRight class="size-4" />
              </Button>
            </div>
          </CardContent>
        </Card>

        <!-- STEP: INDEXERS (FULL MODE) -->
        <Card v-else-if="currentStep === 'indexers'">
          <CardHeader>
            <CardTitle class="flex items-center gap-2">
              <Radio class="size-4" />
              Indexers
            </CardTitle>
            <CardDescription>
              Sync all your indexers in one click from Prowlarr, or add a Newznab/Torznab indexer
              manually.
            </CardDescription>
          </CardHeader>
          <CardContent class="space-y-4">
            <div v-if="indexers.length > 0" class="rounded-md border p-3 text-sm">
              <div class="mb-2 flex items-center justify-between">
                <span class="font-medium">{{ indexers.length }} Indexer(s) Configured</span>
              </div>
              <div class="flex flex-wrap gap-1.5">
                <Badge
                  v-for="idx in indexers"
                  :key="idx.id"
                  variant="secondary"
                  class="flex items-center gap-1 pr-1"
                >
                  {{ idx.name }}
                  <button
                    type="button"
                    class="rounded p-0.5 hover:bg-background/60"
                    aria-label="Remove indexer"
                    @click="removeIndexer(idx.id)"
                  >
                    <Trash2 class="size-3 text-destructive" />
                  </button>
                </Badge>
              </div>
            </div>

            <!-- Mode Tabs -->
            <div class="flex gap-2 border-b pb-3">
              <Button
                type="button"
                size="sm"
                class="h-9 sm:h-8"
                :variant="indexerTab === 'prowlarr' ? 'default' : 'ghost'"
                @click="indexerTab = 'prowlarr'; clearMessages()"
              >
                Prowlarr Sync (Fastest)
              </Button>
              <Button
                type="button"
                size="sm"
                class="h-9 sm:h-8"
                :variant="indexerTab === 'manual' ? 'default' : 'ghost'"
                @click="indexerTab = 'manual'; clearMessages()"
              >
                Manual Newznab / Torznab
              </Button>
            </div>

            <!-- Prowlarr Tab -->
            <div v-if="indexerTab === 'prowlarr'" class="space-y-3">
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div class="space-y-1">
                  <Label for="prowlarr-url">Prowlarr URL</Label>
                  <Input
                    id="prowlarr-url"
                    v-model="prowlarrUrl"
                    class="font-mono text-base sm:text-sm"
                    placeholder="http://prowlarr:9696"
                  />
                </div>
                <div class="space-y-1">
                  <Label for="prowlarr-key">Prowlarr API Key</Label>
                  <Input
                    id="prowlarr-key"
                    v-model="prowlarrApiKey"
                    type="password"
                    class="text-base sm:text-sm"
                    placeholder="Paste Prowlarr API key"
                  />
                </div>
              </div>

              <label class="flex cursor-pointer items-center gap-2.5 py-1 text-sm">
                <input
                  v-model="prowlarrSyncClients"
                  type="checkbox"
                  class="size-4 rounded border-input accent-primary"
                />
                <span>Also import download clients from Prowlarr</span>
              </label>

              <div class="flex flex-wrap gap-2">
                <Button
                  variant="outline"
                  class="h-10 sm:h-9"
                  :disabled="!prowlarrUrl.trim() || !prowlarrApiKey.trim() || testingProwlarr"
                  @click="testProwlarr"
                >
                  {{ testingProwlarr ? 'Testing…' : 'Test Prowlarr' }}
                </Button>
                <Button
                  variant="secondary"
                  class="h-10 sm:h-9"
                  :disabled="!prowlarrUrl.trim() || !prowlarrApiKey.trim() || syncingProwlarr"
                  @click="saveAndSyncProwlarr"
                >
                  {{ syncingProwlarr ? 'Syncing…' : 'Save & Sync Indexers' }}
                </Button>
              </div>
            </div>

            <!-- Manual Tab -->
            <div v-else class="space-y-3">
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div class="space-y-1">
                  <Label for="idx-name">Indexer Name</Label>
                  <Input id="idx-name" v-model="idxName" class="text-base sm:text-sm" placeholder="My Indexer" />
                </div>
                <div class="space-y-1">
                  <Label for="idx-proto">Protocol</Label>
                  <select
                    id="idx-proto"
                    v-model="idxProtocol"
                    class="flex h-10 w-full rounded-md border border-input bg-background px-2.5 text-base sm:h-9 sm:text-sm"
                  >
                    <option value="torznab">Torznab (Torrent)</option>
                    <option value="newznab">Newznab (Usenet)</option>
                  </select>
                </div>
              </div>
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div class="space-y-1">
                  <Label for="idx-url">Base URL</Label>
                  <Input
                    id="idx-url"
                    v-model="idxUrl"
                    class="font-mono text-base sm:text-sm"
                    placeholder="https://indexer.example.com"
                  />
                </div>
                <div class="space-y-1">
                  <Label for="idx-key">API Key</Label>
                  <Input id="idx-key" v-model="idxApiKey" type="password" class="text-base sm:text-sm" />
                </div>
              </div>
              <Button
                variant="secondary"
                class="h-10 sm:h-9"
                :disabled="!idxName.trim() || !idxUrl.trim() || savingIdx"
                @click="addManualIndexer"
              >
                <Plus class="size-4" />
                {{ savingIdx ? 'Adding…' : 'Add Indexer' }}
              </Button>
            </div>

            <div class="flex flex-wrap items-center justify-between gap-2 border-t pt-4">
              <Button variant="ghost" class="h-10 sm:h-9" @click="goBack">
                <ArrowLeft class="size-4" />
                Back
              </Button>
              <Button class="h-10 sm:h-9" @click="goNext">
                {{ indexers.length > 0 ? 'Continue' : 'Skip for now' }}
                <ArrowRight class="size-4" />
              </Button>
            </div>
          </CardContent>
        </Card>

        <!-- STEP: MEDIA SERVER (FULL MODE) -->
        <Card v-else-if="currentStep === 'media_servers'">
          <CardHeader>
            <CardTitle class="flex items-center gap-2">
              <Server class="size-4" />
              Media Server
            </CardTitle>
            <CardDescription>
              Connect Plex, Jellyfin, or Emby so Marquee automatically triggers library refreshes
              when new media is imported.
            </CardDescription>
          </CardHeader>
          <CardContent class="space-y-4">
            <div v-if="mediaServers.length > 0" class="divide-y rounded-md border text-sm">
              <div
                v-for="srv in mediaServers"
                :key="srv.id"
                class="flex items-center justify-between gap-2 px-3 py-2.5"
              >
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-center gap-1.5 font-medium">
                    {{ srv.name }}
                    <Badge variant="secondary" class="text-[10px] uppercase">{{ srv.server_type }}</Badge>
                  </div>
                  <div class="break-all font-mono text-xs text-muted-foreground">{{ srv.base_url }}</div>
                </div>
                <Button
                  size="icon"
                  variant="ghost"
                  class="size-9 shrink-0"
                  aria-label="Remove media server"
                  @click="removeMediaServer(srv.id)"
                >
                  <Trash2 class="size-4 text-destructive" />
                </Button>
              </div>
            </div>

            <div class="flex gap-2 border-b pb-3">
              <Button
                type="button"
                size="sm"
                class="h-9 sm:h-8"
                :variant="msTab === 'plex' ? 'default' : 'ghost'"
                @click="msTab = 'plex'; clearMessages()"
              >
                Plex
              </Button>
              <Button
                type="button"
                size="sm"
                class="h-9 sm:h-8"
                :variant="msTab === 'jellyfin' ? 'default' : 'ghost'"
                @click="msTab = 'jellyfin'; clearMessages()"
              >
                Jellyfin / Emby
              </Button>
            </div>

            <!-- Plex Tab -->
            <div v-if="msTab === 'plex'" class="space-y-3">
              <div v-if="plexServers.length > 0" class="space-y-3 rounded-md border p-3">
                <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div class="space-y-1">
                    <Label for="plex-srv">Discovered Server</Label>
                    <select
                      id="plex-srv"
                      v-model="selectedPlexMachineId"
                      class="flex h-10 w-full rounded-md border border-input bg-background px-2.5 text-base sm:h-9 sm:text-sm"
                      @change="onSelectPlexServer"
                    >
                      <option v-for="s in plexServers" :key="s.machine_id" :value="s.machine_id">
                        {{ s.name }} (v{{ s.product_version }})
                      </option>
                    </select>
                  </div>
                  <div v-if="selectedPlexServer" class="space-y-1">
                    <Label for="plex-conn">Connection URL</Label>
                    <select
                      id="plex-conn"
                      v-model="selectedPlexUri"
                      class="flex h-10 w-full rounded-md border border-input bg-background px-2.5 font-mono text-base sm:h-9 sm:text-sm"
                    >
                      <option v-for="c in selectedPlexServer.connections" :key="c.uri" :value="c.uri">
                        {{ c.uri }} {{ c.local ? '(local)' : c.relay ? '(relay)' : '(remote)' }}
                      </option>
                    </select>
                  </div>
                </div>
                <Button class="h-10 sm:h-9" :disabled="savingMs" @click="saveDiscoveredPlex">
                  <Plus class="size-4" />
                  {{ savingMs ? 'Connecting…' : 'Connect Selected Plex Server' }}
                </Button>
              </div>

              <div v-else-if="!plexManualMode" class="space-y-3">
                <div class="flex flex-wrap items-center gap-2">
                  <Button variant="secondary" class="h-10 sm:h-9" :disabled="plexPolling" @click="startPlexDiscovery">
                    {{ plexPolling ? 'Waiting for Plex.tv sign-in…' : 'Sign in with Plex.tv to Discover Servers' }}
                  </Button>
                  <Button
                    v-if="plexPolling && plexAuthUrl"
                    variant="outline"
                    size="sm"
                    class="h-10 sm:h-9"
                    as="a"
                    :href="plexAuthUrl"
                    target="_blank"
                    rel="noopener noreferrer"
                  >
                    Open Plex.tv
                    <ExternalLink class="size-3.5" />
                  </Button>
                </div>
                <button
                  type="button"
                  class="text-xs text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
                  @click="plexManualMode = true"
                >
                  Or enter Plex URL &amp; X-Plex-Token manually
                </button>
              </div>

              <div v-else class="space-y-3">
                <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div class="space-y-1">
                    <Label for="plex-m-name">Server Name</Label>
                    <Input id="plex-m-name" v-model="plexManualName" class="text-base sm:text-sm" />
                  </div>
                  <div class="space-y-1">
                    <Label for="plex-m-url">Base URL</Label>
                    <Input
                      id="plex-m-url"
                      v-model="plexManualUrl"
                      class="font-mono text-base sm:text-sm"
                      placeholder="http://plex:32400"
                    />
                  </div>
                </div>
                <div class="space-y-1">
                  <Label for="plex-m-tok">X-Plex-Token</Label>
                  <Input id="plex-m-tok" v-model="plexManualToken" type="password" class="text-base sm:text-sm" />
                </div>
                <div class="flex flex-wrap items-center gap-2">
                  <Button variant="secondary" class="h-10 sm:h-9" :disabled="savingMs" @click="saveManualPlex">
                    <Plus class="size-4" />
                    {{ savingMs ? 'Adding…' : 'Add Plex Server' }}
                  </Button>
                  <Button variant="ghost" size="sm" class="h-10 sm:h-9" @click="plexManualMode = false">
                    Use Plex.tv Sign-in
                  </Button>
                </div>
              </div>
            </div>

            <!-- Jellyfin / Emby Tab -->
            <div v-else class="space-y-3">
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div class="space-y-1">
                  <Label for="jf-type">Server Type</Label>
                  <select
                    id="jf-type"
                    v-model="jfType"
                    class="flex h-10 w-full rounded-md border border-input bg-background px-2.5 text-base sm:h-9 sm:text-sm"
                    @change="jfName = jfType === 'emby' ? 'Emby' : 'Jellyfin'"
                  >
                    <option value="jellyfin">Jellyfin</option>
                    <option value="emby">Emby</option>
                  </select>
                </div>
                <div class="space-y-1">
                  <Label for="jf-name">Display Name</Label>
                  <Input id="jf-name" v-model="jfName" class="text-base sm:text-sm" />
                </div>
              </div>
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div class="space-y-1">
                  <Label for="jf-url">Base URL</Label>
                  <Input
                    id="jf-url"
                    v-model="jfUrl"
                    class="font-mono text-base sm:text-sm"
                    placeholder="http://jellyfin:8096"
                  />
                </div>
                <div class="space-y-1">
                  <Label for="jf-tok">API Key</Label>
                  <Input id="jf-tok" v-model="jfToken" type="password" class="text-base sm:text-sm" />
                </div>
              </div>
              <div class="flex flex-wrap gap-2">
                <Button
                  variant="outline"
                  class="h-10 sm:h-9"
                  :disabled="!jfUrl.trim() || testingMs"
                  @click="testJellyfinEmby"
                >
                  {{ testingMs ? 'Testing…' : 'Test Connection' }}
                </Button>
                <Button
                  variant="secondary"
                  class="h-10 sm:h-9"
                  :disabled="!jfName.trim() || !jfUrl.trim() || savingMs"
                  @click="saveJellyfinEmby"
                >
                  <Plus class="size-4" />
                  {{ savingMs ? 'Adding…' : 'Add Server' }}
                </Button>
              </div>
            </div>

            <div class="flex flex-wrap items-center justify-between gap-2 border-t pt-4">
              <Button variant="ghost" class="h-10 sm:h-9" @click="goBack">
                <ArrowLeft class="size-4" />
                Back
              </Button>
              <Button class="h-10 sm:h-9" @click="goNext">
                {{ mediaServers.length > 0 ? 'Continue' : 'Skip for now' }}
                <ArrowRight class="size-4" />
              </Button>
            </div>
          </CardContent>
        </Card>

        <!-- STEP: SUMMARY & LAUNCH -->
        <Card v-else>
          <CardHeader>
            <CardTitle class="flex items-center gap-2">
              <Rocket class="size-4" />
              You're Ready to Launch
            </CardTitle>
            <CardDescription>
              Here's what's configured so far. Anything skipped can be finished anytime from your
              Dashboard checklist or Settings.
            </CardDescription>
          </CardHeader>
          <CardContent class="space-y-4">
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <div class="flex items-center justify-between rounded-md border px-3 py-2 text-sm">
                <span>TMDB Metadata</span>
                <Badge :variant="tmdbAlreadyConfigured ? 'default' : 'outline'">
                  {{ tmdbAlreadyConfigured ? 'Configured' : 'Skipped' }}
                </Badge>
              </div>
              <div class="flex items-center justify-between rounded-md border px-3 py-2 text-sm">
                <span>Libraries</span>
                <Badge :variant="libraries.length > 0 ? 'default' : 'outline'">
                  {{ libraries.length }} configured
                </Badge>
              </div>
              <div class="flex items-center justify-between rounded-md border px-3 py-2 text-sm">
                <span>Download Clients</span>
                <Badge :variant="downloadClients.length > 0 ? 'default' : 'outline'">
                  {{ downloadClients.length }} configured
                </Badge>
              </div>
              <div class="flex items-center justify-between rounded-md border px-3 py-2 text-sm">
                <span>Indexers</span>
                <Badge :variant="indexers.length > 0 ? 'default' : 'outline'">
                  {{ indexers.length }} configured
                </Badge>
              </div>
              <div class="flex items-center justify-between rounded-md border px-3 py-2 text-sm sm:col-span-2">
                <span>Media Servers</span>
                <Badge :variant="mediaServers.length > 0 ? 'default' : 'outline'">
                  {{ mediaServers.length }} configured
                </Badge>
              </div>
            </div>

            <label
              v-if="libraries.length > 0"
              class="flex cursor-pointer items-center gap-2.5 rounded-md border bg-muted/30 px-3 py-2.5 text-sm"
            >
              <input
                v-model="startBackgroundScan"
                type="checkbox"
                class="size-4 rounded border-input accent-primary"
              />
              <span>
                Start a read-only library scan in the background (progress will appear live on the
                Dashboard)
              </span>
            </label>

            <div class="flex flex-wrap items-center justify-between gap-2 pt-2">
              <Button variant="ghost" class="h-10 sm:h-9" @click="goBack">
                <ArrowLeft class="size-4" />
                Back
              </Button>
              <Button
                class="h-10 sm:h-9"
                :disabled="finishing"
                @click="completeWizard(startBackgroundScan)"
              >
                <Rocket class="size-4" />
                {{ finishing ? 'Launching…' : 'Enter Marquee' }}
              </Button>
            </div>
          </CardContent>
        </Card>
      </template>
    </div>
  </div>
</template>

<script setup lang="ts">
import {
  Check,
  ChevronDown,
  ChevronRight,
  CircleCheck,
  CircleX,
  Clock,
  ExternalLink,
  Eye,
  EyeOff,
  FlaskConical,
  KeyRound,
  Pencil,
  Plus,
  Power,
  RefreshCw,
  Server,
  ShieldAlert,
  Trash2,
  Tv,
  X,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

type MediaServerType = 'plex' | 'jellyfin' | 'emby'

interface PathMapping {
  local_prefix: string
  remote_prefix: string
}

interface MediaServer {
  id: string
  name: string
  server_type: MediaServerType
  base_url: string
  has_api_token: boolean
  allow_insecure_tls: boolean
  enabled: boolean
  notify_on_import: boolean
  notify_on_upgrade: boolean
  notify_on_rename: boolean
  notify_on_delete: boolean
  path_mappings: PathMapping[]
  server_name: string | null
  server_version: string | null
  last_status: string | null
  last_error: string | null
  last_synced_at: string | null
}

interface RemoteLibrary {
  id: string
  name: string
  media_type: string
  locations: string[]
}

interface TestResult {
  server_name: string
  server_version: string
  libraries: RemoteLibrary[]
}

interface RefreshResult {
  server_id: string
  server_name: string
  server_type: string
  status: string
  detail: string
}

interface PlexPinResponse {
  pin_id: number
  code: string
  auth_url: string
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

type PlexDiscoveryPollResponse =
  | { status: 'pending' }
  | {
      status: 'authenticated'
      discovery_token: string
      servers: DiscoveredPlexServer[]
    }

const SERVER_TYPE_OPTIONS: { value: MediaServerType; label: string; subtitle: string }[] = [
  { value: 'plex', label: 'Plex Media Server', subtitle: 'OAuth PIN discovery & partial scans' },
  { value: 'jellyfin', label: 'Jellyfin', subtitle: 'API key & targeted path updates' },
  { value: 'emby', label: 'Emby', subtitle: 'API key & targeted path updates' },
]

const servers = ref<MediaServer[]>([])
const loading = ref(true)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

// Modal state
const showForm = ref(false)
const editingId = ref<string | null>(null)
const saving = ref(false)
const testing = ref(false)
const modalError = ref<string | null>(null)
const modalNotice = ref<string | null>(null)
const testResult = ref<TestResult | null>(null)
const showToken = ref(false)

// Collapsible modal sections
const showTriggersSection = ref(false)
const showAdvancedSection = ref(false)

// Card action states
const refreshingId = ref<string | null>(null)
const refreshingAll = ref(false)
const testingCardId = ref<string | null>(null)
const togglingId = ref<string | null>(null)

// Delete confirmation dialog
const deleteTarget = ref<MediaServer | null>(null)
const deleting = ref(false)

// Plex OAuth PIN discovery state
const plexPolling = ref(false)
const plexAuthUrl = ref<string | null>(null)
const plexDiscoveryToken = ref<string | null>(null)
const plexServers = ref<DiscoveredPlexServer[]>([])
const selectedPlexMachineId = ref<string | null>(null)
const showManualPlexToken = ref(false)
let lastAutoFilledPlexName = ''
let plexTimer: ReturnType<typeof setInterval> | null = null

const form = ref({
  name: '',
  server_type: 'plex' as MediaServerType,
  base_url: '',
  api_token: '',
  allow_insecure_tls: false,
  enabled: true,
  notify_on_import: true,
  notify_on_upgrade: true,
  notify_on_rename: true,
  notify_on_delete: true,
  path_mappings: [] as PathMapping[],
})

const isPlex = computed(() => form.value.server_type === 'plex')

const selectedPlexServer = computed(
  () => plexServers.value.find((s) => s.machine_id === selectedPlexMachineId.value) ?? null,
)

const tokenLabel = computed(() =>
  form.value.server_type === 'plex' ? 'X-Plex-Token' : 'API Key',
)

const urlPlaceholder = computed(() => {
  if (form.value.server_type === 'plex') return 'http://plex:32400'
  if (form.value.server_type === 'emby') return 'http://emby:8096'
  return 'http://jellyfin:8096'
})

const enabledServersCount = computed(() => servers.value.filter((s) => s.enabled).length)

const triggersSummary = computed(() => {
  if (!form.value.enabled) return 'Disabled'
  const count = [
    form.value.notify_on_import,
    form.value.notify_on_upgrade,
    form.value.notify_on_rename,
    form.value.notify_on_delete,
  ].filter(Boolean).length
  return `${count}/4 triggers active`
})

const advancedSummary = computed(() => {
  const parts: string[] = []
  if (form.value.path_mappings.length > 0) {
    parts.push(
      `${form.value.path_mappings.length} path mapping${form.value.path_mappings.length === 1 ? '' : 's'}`,
    )
  }
  if (form.value.allow_insecure_tls) {
    parts.push('Self-signed TLS')
  }
  return parts.length > 0 ? parts.join(' · ') : 'Defaults'
})

const discoveredRemotePaths = computed(() => {
  if (!testResult.value) return []
  const seen = new Set<string>()
  const paths: { path: string; libraryName: string }[] = []
  for (const lib of testResult.value.libraries) {
    for (const loc of lib.locations) {
      const trimmed = loc.trim()
      if (trimmed && !seen.has(trimmed)) {
        seen.add(trimmed)
        paths.push({ path: trimmed, libraryName: lib.name })
      }
    }
  }
  return paths
})

const anyModalOpen = computed(() => showForm.value || deleteTarget.value !== null)

watch(anyModalOpen, (open) => {
  if (typeof document !== 'undefined') {
    document.body.style.overflow = open ? 'hidden' : ''
  }
})

function onKeyDown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    if (deleteTarget.value && !deleting.value) {
      deleteTarget.value = null
    } else if (showForm.value && !saving.value) {
      closeForm()
    }
  }
}

function stopPlexPolling() {
  if (plexTimer) {
    clearInterval(plexTimer)
    plexTimer = null
  }
  plexPolling.value = false
  plexAuthUrl.value = null
}

function resetPlexDiscovery() {
  stopPlexPolling()
  plexDiscoveryToken.value = null
  plexServers.value = []
  selectedPlexMachineId.value = null
  showManualPlexToken.value = false
  lastAutoFilledPlexName = ''
}

watch(
  () => form.value.server_type,
  (nextType) => {
    testResult.value = null
    modalError.value = null
    modalNotice.value = null
    if (nextType !== 'plex') {
      resetPlexDiscovery()
    }
  },
)

onBeforeUnmount(() => {
  stopPlexPolling()
  if (typeof document !== 'undefined') {
    document.body.style.overflow = ''
  }
  if (typeof window !== 'undefined') {
    window.removeEventListener('keydown', onKeyDown)
  }
})

async function load() {
  loading.value = true
  error.value = null
  try {
    servers.value = await apiFetch<MediaServer[]>('/api/v1/media-servers')
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load media servers'
  } finally {
    loading.value = false
  }
}

function openCreate() {
  editingId.value = null
  testResult.value = null
  modalError.value = null
  modalNotice.value = null
  showToken.value = false
  showTriggersSection.value = false
  showAdvancedSection.value = false
  resetPlexDiscovery()
  form.value = {
    name: '',
    server_type: 'plex',
    base_url: '',
    api_token: '',
    allow_insecure_tls: false,
    enabled: true,
    notify_on_import: true,
    notify_on_upgrade: true,
    notify_on_rename: true,
    notify_on_delete: true,
    path_mappings: [],
  }
  showForm.value = true
}

function openEdit(srv: MediaServer) {
  editingId.value = srv.id
  testResult.value = null
  modalError.value = null
  modalNotice.value = null
  showToken.value = false
  showTriggersSection.value =
    !srv.enabled ||
    !srv.notify_on_import ||
    !srv.notify_on_upgrade ||
    !srv.notify_on_rename ||
    !srv.notify_on_delete
  showAdvancedSection.value = srv.path_mappings.length > 0 || srv.allow_insecure_tls
  resetPlexDiscovery()
  form.value = {
    name: srv.name,
    server_type: srv.server_type,
    base_url: srv.base_url,
    api_token: '',
    allow_insecure_tls: srv.allow_insecure_tls,
    enabled: srv.enabled,
    notify_on_import: srv.notify_on_import,
    notify_on_upgrade: srv.notify_on_upgrade,
    notify_on_rename: srv.notify_on_rename,
    notify_on_delete: srv.notify_on_delete,
    path_mappings: srv.path_mappings.map((m) => ({ ...m })),
  }
  showForm.value = true
}

function closeForm() {
  stopPlexPolling()
  showForm.value = false
}

function parsePlexHostIp(uri: string): {
  display: string
  isDockerBridge: boolean
  isIpv6: boolean
  isLanIpv4: boolean
} {
  try {
    const u = new URL(uri)
    const port = u.port ? `:${u.port}` : ''
    let host = u.hostname
    let suffix = u.protocol === 'https:' ? 'HTTPS' : 'HTTP'

    if (host.endsWith('.plex.direct')) {
      const firstLabel = host.split('.')[0] ?? host
      const dashedIpv4 = /^\d{1,3}-\d{1,3}-\d{1,3}-\d{1,3}$/.test(firstLabel)
      if (dashedIpv4) {
        host = firstLabel.replace(/-/g, '.')
      } else if (firstLabel.includes('-')) {
        host = firstLabel.replace(/-/g, ':')
      }
      suffix = `${suffix} · plex.direct`
    }

    const isIpv6 = host.includes(':')
    const isDockerBridge = /^172\.(1[6-9]|2\d|3[0-1])\./.test(host)
    const isLanIpv4 = /^192\.168\./.test(host) || /^10\./.test(host)
    const displayHost = isIpv6 && !host.startsWith('[') ? `[${host}]` : host
    return {
      display: `${displayHost}${port} (${suffix})`,
      isDockerBridge,
      isIpv6,
      isLanIpv4,
    }
  } catch {
    return { display: uri, isDockerBridge: false, isIpv6: false, isLanIpv4: false }
  }
}

function rankPlexConnection(conn: DiscoveredPlexConnection): number {
  const info = parsePlexHostIp(conn.uri)
  let score = 0
  if (conn.relay) score += 1000
  else if (!conn.local) score += 500

  if (conn.local && !conn.relay) {
    if (info.isLanIpv4) score += 0
    else if (info.isDockerBridge) score += 200
    else if (info.isIpv6) score += 300
    else score += 100
  } else if (info.isIpv6) {
    score += 50
  }

  // Prefer direct HTTP on LAN (avoids DNS rebind issues) and HTTPS on remote
  if (conn.local && conn.protocol === 'https') score += 10
  if (!conn.local && conn.protocol !== 'https') score += 10
  return score
}

function formatPlexConnectionLabel(conn: DiscoveredPlexConnection): string {
  const info = parsePlexHostIp(conn.uri)
  const tag = conn.relay
    ? 'Relay'
    : conn.local
      ? info.isDockerBridge
        ? 'Docker/Local'
        : 'Local'
      : 'Remote'
  return `[${tag}] ${info.display}`
}

const groupedPlexConnections = computed(() => {
  const conns = selectedPlexServer.value?.connections ?? []
  const sorted = [...conns].sort((a, b) => rankPlexConnection(a) - rankPlexConnection(b))
  return {
    all: sorted,
    local: sorted.filter((c) => c.local && !c.relay),
    remote: sorted.filter((c) => !c.local && !c.relay),
    relay: sorted.filter((c) => c.relay),
  }
})

const selectedPlexConnectionValue = computed({
  get() {
    const cur = form.value.base_url.trim()
    const match = groupedPlexConnections.value.all.find((c) => c.uri === cur)
    return match ? match.uri : '__custom__'
  },
  set(val: string) {
    if (val && val !== '__custom__') {
      form.value.base_url = val
      testResult.value = null
    }
  },
})

function selectDiscoveredPlexServer(srv: DiscoveredPlexServer, preserveExistingUrl = false) {
  selectedPlexMachineId.value = srv.machine_id
  testResult.value = null
  if (!form.value.name.trim() || form.value.name === lastAutoFilledPlexName) {
    form.value.name = srv.name
    lastAutoFilledPlexName = srv.name
  }
  const best = [...srv.connections].sort((a, b) => rankPlexConnection(a) - rankPlexConnection(b))[0]
  if ((!preserveExistingUrl || !form.value.base_url.trim()) && best) {
    form.value.base_url = best.uri
  }
}

async function startPlexSignIn() {
  modalError.value = null
  modalNotice.value = null
  stopPlexPolling()
  plexPolling.value = true

  try {
    const pin = await apiFetch<PlexPinResponse>('/api/v1/media-servers/plex/pin', {
      method: 'POST',
    })
    plexAuthUrl.value = pin.auth_url
    window.open(pin.auth_url, '_blank', 'noopener,noreferrer')

    let attempts = 0
    let pollInFlight = false
    plexTimer = setInterval(async () => {
      if (pollInFlight) return
      attempts += 1
      if (attempts > 90) {
        stopPlexPolling()
        modalError.value = 'Plex sign-in timed out. Please try again.'
        return
      }
      pollInFlight = true
      try {
        const res = await apiFetch<PlexDiscoveryPollResponse>(
          `/api/v1/media-servers/plex/pin/${pin.pin_id}`,
        )
        if (res.status === 'authenticated') {
          stopPlexPolling()
          plexDiscoveryToken.value = res.discovery_token
          plexServers.value = res.servers
          showManualPlexToken.value = false
          form.value.api_token = ''

          if (res.servers.length > 0 && res.servers[0]) {
            selectDiscoveredPlexServer(res.servers[0], Boolean(editingId.value))
            modalNotice.value = `Signed in to Plex — found ${res.servers.length} server(s).`
          } else {
            modalNotice.value =
              'Signed in to Plex, but no Plex Media Servers were advertised on your account. You can still enter your Server URL manually.'
          }
        }
      } catch (err) {
        stopPlexPolling()
        modalError.value = err instanceof ApiError ? err.displayMessage() : 'Plex sign-in failed'
      } finally {
        pollInFlight = false
      }
    }, 2000)
  } catch (err) {
    stopPlexPolling()
    modalError.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to start Plex sign-in'
  }
}

function addMapping(remotePrefix = '/media') {
  showAdvancedSection.value = true
  form.value.path_mappings.push({ local_prefix: '/data/media', remote_prefix: remotePrefix })
}

function removeMapping(idx: number) {
  form.value.path_mappings.splice(idx, 1)
}

async function testFormConnection() {
  testing.value = true
  modalError.value = null
  modalNotice.value = null
  testResult.value = null
  try {
    const res = await apiFetch<TestResult>('/api/v1/media-servers/test', {
      method: 'POST',
      body: JSON.stringify({
        id: editingId.value,
        server_type: form.value.server_type,
        base_url: form.value.base_url,
        api_token: form.value.api_token || null,
        plex_discovery_token: isPlex.value ? plexDiscoveryToken.value : null,
        plex_machine_id: isPlex.value ? selectedPlexMachineId.value : null,
        allow_insecure_tls: form.value.allow_insecure_tls,
      }),
    })
    testResult.value = res
    modalNotice.value = `Connected to ${res.server_name} (v${res.server_version}) — found ${res.libraries.length} library section(s).`
    if (editingId.value) {
      await load()
    }
  } catch (err) {
    modalError.value = err instanceof ApiError ? err.displayMessage() : 'Connection test failed'
  } finally {
    testing.value = false
  }
}

async function testSavedServer(srv: MediaServer) {
  testingCardId.value = srv.id
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<TestResult>('/api/v1/media-servers/test', {
      method: 'POST',
      body: JSON.stringify({ id: srv.id }),
    })
    notice.value = `${srv.name}: Connected to ${res.server_name} (v${res.server_version}) — ${res.libraries.length} library section(s).`
    await load()
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : `Connection test failed for ${srv.name}`
    await load()
  } finally {
    testingCardId.value = null
  }
}

async function toggleEnabled(srv: MediaServer) {
  togglingId.value = srv.id
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/media-servers/${srv.id}`, {
      method: 'PUT',
      body: JSON.stringify({
        name: srv.name,
        server_type: srv.server_type,
        base_url: srv.base_url,
        api_token: null,
        allow_insecure_tls: srv.allow_insecure_tls,
        enabled: !srv.enabled,
        notify_on_import: srv.notify_on_import,
        notify_on_upgrade: srv.notify_on_upgrade,
        notify_on_rename: srv.notify_on_rename,
        notify_on_delete: srv.notify_on_delete,
        path_mappings: srv.path_mappings,
      }),
    })
    notice.value = `${srv.name} ${srv.enabled ? 'disabled' : 'enabled'}.`
    await load()
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : `Failed to update ${srv.name}`
  } finally {
    togglingId.value = null
  }
}

async function saveServer() {
  saving.value = true
  modalError.value = null
  modalNotice.value = null
  error.value = null
  notice.value = null
  try {
    const payload = {
      name: form.value.name,
      server_type: form.value.server_type,
      base_url: form.value.base_url,
      api_token: form.value.api_token || null,
      plex_discovery_token: isPlex.value ? plexDiscoveryToken.value : null,
      plex_machine_id: isPlex.value ? selectedPlexMachineId.value : null,
      allow_insecure_tls: form.value.allow_insecure_tls,
      enabled: form.value.enabled,
      notify_on_import: form.value.notify_on_import,
      notify_on_upgrade: form.value.notify_on_upgrade,
      notify_on_rename: form.value.notify_on_rename,
      notify_on_delete: form.value.notify_on_delete,
      path_mappings: form.value.path_mappings,
    }
    if (editingId.value) {
      await apiFetch(`/api/v1/media-servers/${editingId.value}`, {
        method: 'PUT',
        body: JSON.stringify(payload),
      })
      notice.value = `Updated "${form.value.name}".`
    } else {
      await apiFetch('/api/v1/media-servers', {
        method: 'POST',
        body: JSON.stringify(payload),
      })
      notice.value = `Added "${form.value.name}".`
    }
    closeForm()
    await load()
  } catch (err) {
    modalError.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to save media server'
  } finally {
    saving.value = false
  }
}

async function confirmDeleteServer() {
  if (!deleteTarget.value) return
  deleting.value = true
  error.value = null
  notice.value = null
  const target = deleteTarget.value
  try {
    await apiFetch(`/api/v1/media-servers/${target.id}`, { method: 'DELETE' })
    deleteTarget.value = null
    notice.value = `Removed "${target.name}".`
    await load()
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : 'Failed to delete media server'
  } finally {
    deleting.value = false
  }
}

async function refreshNow(srv: MediaServer) {
  refreshingId.value = srv.id
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<RefreshResult>(`/api/v1/media-servers/${srv.id}/refresh`, {
      method: 'POST',
      body: JSON.stringify({}),
    })
    notice.value = `${srv.name}: ${res.detail}`
    await load()
  } catch (err) {
    error.value =
      err instanceof ApiError ? err.displayMessage() : `Refresh failed for ${srv.name}`
    await load()
  } finally {
    refreshingId.value = null
  }
}

async function refreshAllNow() {
  refreshingAll.value = true
  error.value = null
  notice.value = null
  try {
    const results = await apiFetch<RefreshResult[]>('/api/v1/media-servers/refresh-all', {
      method: 'POST',
    })
    const okCount = results.filter((r) => r.status === 'ok').length
    const errCount = results.length - okCount
    if (results.length === 0) {
      notice.value = 'No enabled media servers to refresh.'
    } else if (errCount === 0) {
      notice.value = `Triggered refresh on ${okCount} media server${okCount === 1 ? '' : 's'}.`
    } else {
      error.value = `Refreshed ${okCount} server(s), but ${errCount} failed. Check server cards for details.`
    }
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to refresh media servers'
  } finally {
    refreshingAll.value = false
  }
}

function serverLabel(t: string): string {
  if (t === 'plex') return 'Plex'
  if (t === 'jellyfin') return 'Jellyfin'
  if (t === 'emby') return 'Emby'
  return t
}

function formatRelativeTime(iso: string | null): string {
  if (!iso) return 'Never synced'
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return 'Unknown'
  const diffSec = Math.max(0, Math.floor((Date.now() - date.getTime()) / 1000))
  if (diffSec < 60) return 'Just now'
  const diffMin = Math.floor(diffSec / 60)
  if (diffMin < 60) return `${diffMin}m ago`
  const diffHr = Math.floor(diffMin / 60)
  if (diffHr < 24) return `${diffHr}h ago`
  const diffDays = Math.floor(diffHr / 24)
  if (diffDays < 30) return `${diffDays}d ago`
  return date.toLocaleDateString()
}

onMounted(() => {
  load()
  if (typeof window !== 'undefined') {
    window.addEventListener('keydown', onKeyDown)
  }
})
</script>

<template>
  <div class="space-y-6">
    <!-- Top Action Bar -->
    <div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
      <div class="min-w-0">
        <p class="text-sm text-muted-foreground">
          Connect Plex, Jellyfin, or Emby to automatically trigger targeted library scans after
          imports, upgrades, renames, and deletions.
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-2 shrink-0">
        <Button
          v-if="enabledServersCount > 0"
          size="sm"
          variant="outline"
          class="h-10 sm:h-8"
          :disabled="refreshingAll"
          @click="refreshAllNow"
        >
          <RefreshCw class="size-4" :class="{ 'animate-spin': refreshingAll }" />
          {{ refreshingAll ? 'Refreshing…' : 'Refresh All' }}
        </Button>
        <Button size="sm" class="h-10 sm:h-8" @click="openCreate">
          <Plus class="size-4" />
          Add Media Server
        </Button>
      </div>
    </div>

    <!-- Page Feedback Banners -->
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 px-3.5 py-2.5 text-sm text-destructive break-words"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3.5 py-2.5 text-sm text-emerald-700 dark:text-emerald-300 break-words"
    >
      {{ notice }}
    </div>

    <!-- Configured Servers List -->
    <Card>
      <CardHeader class="p-4 sm:p-6">
        <CardTitle class="text-base">Connected Media Servers</CardTitle>
        <CardDescription>
          When media is imported, upgraded, renamed, or deleted, Marquee notifies enabled servers in
          the background.
        </CardDescription>
      </CardHeader>
      <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
        <p v-if="loading" class="text-sm text-muted-foreground">Loading media servers…</p>
        <div
          v-else-if="servers.length === 0"
          class="flex flex-col items-center justify-center gap-3 rounded-md border border-dashed py-10 px-4 text-center"
        >
          <Tv class="size-8 text-muted-foreground/60" />
          <div class="space-y-1">
            <p class="text-sm font-medium">No media servers connected yet</p>
            <p class="max-w-md text-xs text-muted-foreground">
              Add your Plex, Jellyfin, or Emby server so newly imported movies and episodes appear
              instantly.
            </p>
          </div>
          <Button size="sm" class="h-10 sm:h-8" @click="openCreate">
            <Plus class="size-4" />
            Add Media Server
          </Button>
        </div>
        <div v-else class="divide-y rounded-md border">
          <div
            v-for="srv in servers"
            :key="srv.id"
            class="flex flex-col gap-3 p-3.5 sm:flex-row sm:items-center sm:justify-between"
            :class="{ 'opacity-70': !srv.enabled }"
          >
            <div class="min-w-0 flex-1 space-y-1.5">
              <div class="flex flex-wrap items-center gap-2">
                <span class="max-w-full truncate text-sm font-medium">{{ srv.name }}</span>
                <Badge variant="outline">{{ serverLabel(srv.server_type) }}</Badge>
                <Badge v-if="!srv.enabled" variant="secondary">Disabled</Badge>
                <Badge v-else-if="srv.last_status === 'ok'" variant="success">
                  <CircleCheck class="mr-1 size-3" />
                  Healthy
                </Badge>
                <Badge v-else-if="srv.last_status === 'error'" variant="destructive">
                  <CircleX class="mr-1 size-3" />
                  Error
                </Badge>
                <Badge v-else variant="outline">Untested</Badge>
                <Badge
                  v-if="srv.allow_insecure_tls"
                  variant="outline"
                  class="border-amber-500/40 bg-amber-500/10 text-amber-600 dark:text-amber-300"
                >
                  Self-Signed TLS
                </Badge>
              </div>

              <p class="break-all font-mono text-xs text-muted-foreground">{{ srv.base_url }}</p>

              <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
                <span v-if="srv.server_name" class="font-medium text-foreground/80">
                  {{ srv.server_name
                  }}<template v-if="srv.server_version"> v{{ srv.server_version }}</template>
                </span>
                <span class="inline-flex items-center gap-1">
                  <Clock class="size-3 shrink-0" />
                  {{ formatRelativeTime(srv.last_synced_at) }}
                </span>
                <span v-if="srv.path_mappings.length > 0">
                  {{ srv.path_mappings.length }} path mapping{{
                    srv.path_mappings.length === 1 ? '' : 's'
                  }}
                </span>
              </div>

              <div class="flex flex-wrap items-center gap-1.5 pt-0.5">
                <Badge
                  v-if="srv.notify_on_import"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  Import
                </Badge>
                <Badge
                  v-if="srv.notify_on_upgrade"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  Upgrade
                </Badge>
                <Badge
                  v-if="srv.notify_on_rename"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  Rename
                </Badge>
                <Badge
                  v-if="srv.notify_on_delete"
                  variant="secondary"
                  class="px-1.5 py-0 text-[11px] font-normal"
                >
                  Delete
                </Badge>
              </div>

              <p v-if="srv.last_error" class="break-words text-xs text-destructive">
                {{ srv.last_error }}
              </p>
            </div>

            <div class="flex flex-wrap items-center gap-1.5 shrink-0">
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="testingCardId === srv.id"
                @click="testSavedServer(srv)"
              >
                <FlaskConical
                  class="size-3.5"
                  :class="{ 'animate-pulse': testingCardId === srv.id }"
                />
                {{ testingCardId === srv.id ? 'Testing…' : 'Test' }}
              </Button>
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="refreshingId === srv.id"
                @click="refreshNow(srv)"
              >
                <RefreshCw
                  class="size-3.5"
                  :class="{ 'animate-spin': refreshingId === srv.id }"
                />
                Refresh
              </Button>
              <Button
                size="sm"
                variant="ghost"
                class="size-10 p-0 sm:size-8"
                :disabled="togglingId === srv.id"
                :aria-label="`${srv.enabled ? 'Disable' : 'Enable'} ${srv.name}`"
                @click="toggleEnabled(srv)"
              >
                <Power
                  class="size-4 sm:size-3.5"
                  :class="srv.enabled ? 'text-emerald-600 dark:text-emerald-400' : 'text-muted-foreground'"
                />
              </Button>
              <Button
                size="sm"
                variant="ghost"
                class="size-10 p-0 sm:size-8"
                :aria-label="`Edit ${srv.name}`"
                @click="openEdit(srv)"
              >
                <Pencil class="size-4 sm:size-3.5" />
              </Button>
              <Button
                size="sm"
                variant="ghost"
                class="size-10 p-0 sm:size-8"
                :aria-label="`Delete ${srv.name}`"
                @click="deleteTarget = srv"
              >
                <Trash2 class="size-4 text-destructive sm:size-3.5" />
              </Button>
            </div>
          </div>
        </div>
      </CardContent>
    </Card>

    <!-- Standardized Add / Edit Media Server Modal -->
    <div
      v-if="showForm"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-3 backdrop-blur-xs sm:p-4"
      role="dialog"
      aria-modal="true"
      :aria-label="editingId ? 'Edit Media Server' : 'Add Media Server'"
      @click.self="!saving && closeForm()"
    >
      <div
        class="flex max-h-[90dvh] w-full max-w-2xl flex-col overflow-hidden rounded-lg border bg-background shadow-xl"
      >
        <!-- Pinned Header -->
        <div class="flex items-start justify-between gap-3 border-b px-4 py-3.5 sm:px-6">
          <div class="min-w-0">
            <h2 class="text-base font-semibold">
              {{ editingId ? 'Edit Media Server' : 'Add Media Server' }}
            </h2>
            <p class="mt-0.5 text-xs text-muted-foreground">
              API tokens are encrypted at rest with ChaCha20-Poly1305 and sent only via headers.
            </p>
          </div>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            class="size-10 shrink-0 p-0 sm:size-8"
            aria-label="Close modal"
            :disabled="saving"
            @click="closeForm"
          >
            <X class="size-4" />
          </Button>
        </div>

        <!-- Scrollable Body -->
        <form
          id="media-server-form"
          class="min-h-0 flex-1 space-y-4 overflow-y-auto px-4 py-4 sm:px-6"
          @submit.prevent="saveServer"
        >
          <div
            v-if="modalError"
            class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive break-words"
          >
            {{ modalError }}
          </div>
          <div
            v-if="modalNotice"
            class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-700 dark:text-emerald-300 break-words"
          >
            {{ modalNotice }}
          </div>

          <!-- Server Type Picker -->
          <div class="space-y-1.5">
            <Label>Server Type</Label>
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-3">
              <button
                v-for="opt in SERVER_TYPE_OPTIONS"
                :key="opt.value"
                type="button"
                class="flex min-h-12 flex-col items-start rounded-md border p-2.5 text-left transition-colors"
                :class="
                  form.server_type === opt.value
                    ? 'border-primary bg-primary/10'
                    : 'border-border bg-card hover:bg-muted/40'
                "
                @click="form.server_type = opt.value"
              >
                <span class="text-sm font-medium">{{ opt.label }}</span>
                <span class="mt-0.5 text-[11px] text-muted-foreground">{{ opt.subtitle }}</span>
              </button>
            </div>
          </div>

          <!-- Display Name -->
          <div class="space-y-1.5">
            <Label for="ms-name">Display Name</Label>
            <Input
              id="ms-name"
              v-model="form.name"
              class="text-base sm:text-sm"
              placeholder="Living Room Plex"
              required
            />
          </div>

          <!-- Plex Sign-In & Server Discovery Panel -->
          <div
            v-if="isPlex"
            class="space-y-3 rounded-md border border-amber-500/30 bg-amber-500/5 p-3.5"
          >
            <div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
              <div class="min-w-0 space-y-1">
                <div class="flex flex-wrap items-center gap-2">
                  <p class="text-sm font-medium">Plex Account Sign-In</p>
                  <Badge v-if="plexDiscoveryToken" variant="success">
                    <Check class="mr-1 size-3" />
                    Signed In
                  </Badge>
                </div>
                <p class="text-xs text-muted-foreground">
                  Sign in with your Plex.tv account to authenticate automatically and discover your
                  servers.
                </p>
              </div>
              <div class="flex flex-wrap items-center gap-2 shrink-0">
                <Button
                  v-if="!plexPolling"
                  type="button"
                  size="sm"
                  class="h-10 sm:h-8"
                  :variant="plexDiscoveryToken ? 'outline' : 'default'"
                  @click="startPlexSignIn"
                >
                  <ExternalLink class="size-3.5" />
                  {{
                    plexDiscoveryToken || editingId
                      ? 'Re-authenticate with Plex'
                      : 'Sign in with Plex'
                  }}
                </Button>
                <Button
                  v-else
                  type="button"
                  size="sm"
                  class="h-10 sm:h-8"
                  variant="outline"
                  @click="stopPlexPolling"
                >
                  Cancel
                </Button>
              </div>
            </div>

            <!-- Waiting for Plex OAuth popup -->
            <div
              v-if="plexPolling"
              class="flex flex-wrap items-center justify-between gap-2 rounded-md border bg-background/60 px-3 py-2.5 text-xs"
            >
              <div class="flex items-center gap-2 text-muted-foreground">
                <RefreshCw class="size-3.5 animate-spin text-foreground" />
                <span>Waiting for Plex authorization in the opened tab…</span>
              </div>
              <a
                v-if="plexAuthUrl"
                :href="plexAuthUrl"
                target="_blank"
                rel="noopener noreferrer"
                class="inline-flex min-h-8 items-center gap-1 font-medium text-foreground underline underline-offset-4"
              >
                Open Plex sign-in page
                <ExternalLink class="size-3" />
              </a>
            </div>

            <!-- Discovered Servers List -->
            <div v-if="plexServers.length > 0" class="space-y-2">
              <p class="text-xs font-medium text-muted-foreground">Discovered Plex Servers</p>
              <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <button
                  v-for="srv in plexServers"
                  :key="srv.machine_id"
                  type="button"
                  class="flex min-h-12 items-start justify-between gap-2 rounded-md border p-2.5 text-left transition-colors"
                  :class="
                    selectedPlexMachineId === srv.machine_id
                      ? 'border-primary bg-primary/10'
                      : 'border-border bg-background/60 hover:bg-muted/40'
                  "
                  @click="selectDiscoveredPlexServer(srv)"
                >
                  <div class="min-w-0 flex-1 space-y-0.5">
                    <div class="flex items-center gap-1.5">
                      <Server class="size-3.5 shrink-0 text-muted-foreground" />
                      <span class="truncate text-sm font-medium">{{ srv.name }}</span>
                    </div>
                    <p v-if="srv.product_version" class="text-xs text-muted-foreground">
                      v{{ srv.product_version }}
                    </p>
                  </div>
                  <Badge :variant="srv.owned ? 'secondary' : 'outline'" class="shrink-0">
                    {{ srv.owned ? 'Owned' : 'Shared' }}
                  </Badge>
                </button>
              </div>
            </div>

            <!-- Discovered Connection Endpoints for Selected Server -->
            <div
              v-if="selectedPlexServer && groupedPlexConnections.all.length > 0"
              class="space-y-1.5"
            >
              <Label for="plex-connection-select" class="text-xs font-medium text-muted-foreground">
                Connection Endpoint ({{ groupedPlexConnections.all.length }} discovered)
              </Label>
              <select
                id="plex-connection-select"
                v-model="selectedPlexConnectionValue"
                class="flex h-10 w-full rounded-md border border-input bg-background px-3 py-1 text-base shadow-xs focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring sm:h-9 sm:text-sm"
              >
                <option v-if="selectedPlexConnectionValue === '__custom__'" value="__custom__">
                  Custom URL (entered below)
                </option>
                <optgroup v-if="groupedPlexConnections.local.length > 0" label="Local Network">
                  <option
                    v-for="conn in groupedPlexConnections.local"
                    :key="conn.uri"
                    :value="conn.uri"
                  >
                    {{ formatPlexConnectionLabel(conn) }}
                  </option>
                </optgroup>
                <optgroup v-if="groupedPlexConnections.remote.length > 0" label="Remote">
                  <option
                    v-for="conn in groupedPlexConnections.remote"
                    :key="conn.uri"
                    :value="conn.uri"
                  >
                    {{ formatPlexConnectionLabel(conn) }}
                  </option>
                </optgroup>
                <optgroup v-if="groupedPlexConnections.relay.length > 0" label="Relay (Indirect)">
                  <option
                    v-for="conn in groupedPlexConnections.relay"
                    :key="conn.uri"
                    :value="conn.uri"
                  >
                    {{ formatPlexConnectionLabel(conn) }}
                  </option>
                </optgroup>
              </select>
            </div>

            <div class="pt-0.5">
              <Button
                type="button"
                variant="ghost"
                size="sm"
                class="h-9 px-2 text-xs text-muted-foreground hover:text-foreground sm:h-7"
                @click="showManualPlexToken = !showManualPlexToken"
              >
                <KeyRound class="size-3.5" />
                {{
                  showManualPlexToken
                    ? 'Hide manual X-Plex-Token'
                    : 'Enter X-Plex-Token manually instead'
                }}
              </Button>
            </div>
          </div>

          <!-- Server URL & Token -->
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5" :class="{ 'sm:col-span-2': isPlex && !showManualPlexToken }">
              <Label for="ms-url">Server URL</Label>
              <Input
                id="ms-url"
                v-model="form.base_url"
                class="text-base sm:text-sm"
                :placeholder="urlPlaceholder"
                required
              />
              <p v-if="isPlex" class="text-xs text-muted-foreground">
                Pick a discovered endpoint above or override with your internal URL (e.g.
                <code class="font-mono">http://plex:32400</code>).
              </p>
            </div>
            <div v-if="!isPlex || showManualPlexToken" class="space-y-1.5">
              <Label for="ms-token">{{ tokenLabel }}</Label>
              <div class="flex items-center gap-1.5">
                <Input
                  id="ms-token"
                  v-model="form.api_token"
                  :type="showToken ? 'text' : 'password'"
                  class="min-w-0 flex-1 text-base sm:text-sm"
                  :placeholder="editingId ? 'Leave blank to keep stored token' : 'Paste token'"
                />
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  class="size-10 shrink-0 p-0 sm:size-9"
                  :aria-label="showToken ? 'Hide token' : 'Show token'"
                  @click="showToken = !showToken"
                >
                  <EyeOff v-if="showToken" class="size-4" />
                  <Eye v-else class="size-4" />
                </Button>
              </div>
            </div>
          </div>

          <!-- Discovered Libraries Preview (with one-click path mapping assist) -->
          <div
            v-if="testResult"
            class="space-y-2 rounded-md border border-emerald-500/30 bg-emerald-500/5 p-3 text-xs"
          >
            <p class="font-medium text-emerald-700 dark:text-emerald-300">
              {{ testResult.server_name }} · v{{ testResult.server_version }}
            </p>
            <div v-if="testResult.libraries.length > 0" class="flex flex-wrap gap-1.5">
              <Badge v-for="lib in testResult.libraries" :key="lib.id" variant="secondary">
                {{ lib.name }} ({{ lib.media_type }})
              </Badge>
            </div>
            <div v-if="discoveredRemotePaths.length > 0" class="space-y-1.5 pt-1">
              <p class="text-[11px] text-muted-foreground">
                Detected remote paths (click to prefill a Path Mapping):
              </p>
              <div class="flex flex-wrap gap-1.5">
                <button
                  v-for="item in discoveredRemotePaths"
                  :key="item.path"
                  type="button"
                  class="inline-flex min-h-8 items-center gap-1 rounded border bg-background/80 px-2 py-1 font-mono text-[11px] hover:bg-muted sm:min-h-6"
                  @click="addMapping(item.path)"
                >
                  <Plus class="size-3 shrink-0" />
                  <span class="break-all">{{ item.path }}</span>
                </button>
              </div>
            </div>
          </div>

          <!-- Collapsible Section: Event Triggers -->
          <div class="rounded-md border">
            <button
              type="button"
              class="flex min-h-11 w-full items-center justify-between gap-2 px-3.5 py-2.5 text-left text-sm font-medium hover:bg-muted/40"
              @click="showTriggersSection = !showTriggersSection"
            >
              <span class="flex items-center gap-2">
                <ChevronDown v-if="showTriggersSection" class="size-4 text-muted-foreground" />
                <ChevronRight v-else class="size-4 text-muted-foreground" />
                Event Triggers & Status
              </span>
              <Badge variant="secondary" class="text-xs font-normal">
                {{ triggersSummary }}
              </Badge>
            </button>
            <div v-if="showTriggersSection" class="space-y-1 border-t px-3.5 py-3 text-sm">
              <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                <input v-model="form.enabled" type="checkbox" class="size-4 rounded border-input" />
                <span>Enabled</span>
              </label>
              <div class="grid grid-cols-1 gap-1 pt-1 sm:grid-cols-2">
                <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                  <input
                    v-model="form.notify_on_import"
                    type="checkbox"
                    class="size-4 rounded border-input"
                  />
                  <span>Refresh on Import</span>
                </label>
                <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                  <input
                    v-model="form.notify_on_upgrade"
                    type="checkbox"
                    class="size-4 rounded border-input"
                  />
                  <span>Refresh on Upgrade</span>
                </label>
                <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                  <input
                    v-model="form.notify_on_rename"
                    type="checkbox"
                    class="size-4 rounded border-input"
                  />
                  <span>Refresh on Rename / Organize</span>
                </label>
                <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                  <input
                    v-model="form.notify_on_delete"
                    type="checkbox"
                    class="size-4 rounded border-input"
                  />
                  <span>Refresh on Delete</span>
                </label>
              </div>
            </div>
          </div>

          <!-- Collapsible Section: Path Mappings & TLS -->
          <div class="rounded-md border">
            <button
              type="button"
              class="flex min-h-11 w-full items-center justify-between gap-2 px-3.5 py-2.5 text-left text-sm font-medium hover:bg-muted/40"
              @click="showAdvancedSection = !showAdvancedSection"
            >
              <span class="flex items-center gap-2">
                <ChevronDown v-if="showAdvancedSection" class="size-4 text-muted-foreground" />
                <ChevronRight v-else class="size-4 text-muted-foreground" />
                Path Mappings & TLS
              </span>
              <Badge variant="secondary" class="text-xs font-normal">
                {{ advancedSummary }}
              </Badge>
            </button>
            <div v-if="showAdvancedSection" class="space-y-4 border-t px-3.5 py-3">
              <div class="space-y-2.5">
                <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
                  <div class="min-w-0">
                    <p class="text-xs font-medium">Path Mappings (Optional)</p>
                    <p class="text-xs text-muted-foreground">
                      Map Marquee's local path prefix to the mount path inside Plex/Jellyfin for
                      targeted partial scans.
                    </p>
                  </div>
                  <Button
                    size="sm"
                    variant="outline"
                    type="button"
                    class="h-10 shrink-0 sm:h-8"
                    @click="addMapping()"
                  >
                    <Plus class="size-3.5" />
                    Add Mapping
                  </Button>
                </div>
                <div
                  v-for="(mapping, idx) in form.path_mappings"
                  :key="idx"
                  class="grid grid-cols-1 items-center gap-2 sm:grid-cols-[1fr_1fr_auto]"
                >
                  <Input
                    v-model="mapping.local_prefix"
                    class="text-base sm:text-sm"
                    placeholder="Marquee path (e.g. /data/movies)"
                  />
                  <Input
                    v-model="mapping.remote_prefix"
                    class="text-base sm:text-sm"
                    placeholder="Server path (e.g. /movies)"
                  />
                  <Button
                    size="sm"
                    variant="ghost"
                    type="button"
                    class="size-10 p-0 sm:size-8"
                    aria-label="Remove path mapping"
                    @click="removeMapping(idx)"
                  >
                    <Trash2 class="size-4 text-muted-foreground sm:size-3.5" />
                  </Button>
                </div>
              </div>

              <div class="border-t pt-3">
                <label class="flex min-h-10 cursor-pointer items-start gap-2.5 text-sm sm:min-h-8">
                  <input
                    v-model="form.allow_insecure_tls"
                    type="checkbox"
                    class="mt-0.5 size-4 shrink-0 rounded border-input"
                  />
                  <span class="min-w-0">
                    <span class="block font-medium">Allow Self-Signed TLS</span>
                    <span class="block text-xs text-muted-foreground">
                      Skip certificate verification for local HTTPS servers with self-signed certs.
                    </span>
                  </span>
                </label>
              </div>
            </div>
          </div>
        </form>

        <!-- Pinned Footer -->
        <div
          class="flex flex-wrap items-center justify-between gap-2 border-t bg-muted/20 px-4 py-3 sm:px-6"
        >
          <Button
            type="button"
            variant="outline"
            size="sm"
            class="h-10 sm:h-8"
            :disabled="testing || saving"
            @click="testFormConnection"
          >
            <FlaskConical class="size-3.5" />
            {{ testing ? 'Testing…' : 'Test Connection' }}
          </Button>
          <div class="flex flex-wrap items-center gap-2">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              class="h-10 sm:h-8"
              :disabled="saving"
              @click="closeForm"
            >
              Cancel
            </Button>
            <Button
              type="submit"
              form="media-server-form"
              size="sm"
              class="h-10 sm:h-8"
              :disabled="saving"
            >
              {{ saving ? 'Saving…' : editingId ? 'Save Changes' : 'Add Server' }}
            </Button>
          </div>
        </div>
      </div>
    </div>

    <!-- Delete Confirmation Modal -->
    <div
      v-if="deleteTarget"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-3 backdrop-blur-xs sm:p-4"
      role="dialog"
      aria-modal="true"
      aria-label="Delete Media Server"
      @click.self="!deleting && (deleteTarget = null)"
    >
      <div
        class="flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden rounded-lg border bg-background shadow-xl"
      >
        <div class="flex items-start gap-3 border-b px-4 py-3.5 sm:px-5">
          <ShieldAlert class="mt-0.5 size-5 shrink-0 text-destructive" />
          <div class="min-w-0">
            <h2 class="text-base font-semibold">Remove Media Server</h2>
            <p class="mt-0.5 text-xs text-muted-foreground">
              Marquee will stop sending library refresh notifications to this server.
            </p>
          </div>
        </div>
        <div class="min-h-0 flex-1 overflow-y-auto px-4 py-4 text-sm sm:px-5">
          Are you sure you want to remove
          <span class="font-semibold break-words">"{{ deleteTarget.name }}"</span>? This deletes its
          stored credentials and path mappings.
        </div>
        <div class="flex items-center justify-end gap-2 border-t bg-muted/20 px-4 py-3 sm:px-5">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            class="h-10 sm:h-8"
            :disabled="deleting"
            @click="deleteTarget = null"
          >
            Cancel
          </Button>
          <Button
            type="button"
            variant="destructive"
            size="sm"
            class="h-10 sm:h-8"
            :disabled="deleting"
            @click="confirmDeleteServer"
          >
            {{ deleting ? 'Removing…' : 'Remove Server' }}
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>

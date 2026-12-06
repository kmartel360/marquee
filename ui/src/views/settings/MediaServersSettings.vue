<script setup lang="ts">
import {
  Check,
  CircleCheck,
  CircleX,
  ExternalLink,
  KeyRound,
  Pencil,
  Plus,
  RefreshCw,
  Server,
  Trash2,
  Tv,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

interface PathMapping {
  local_prefix: string
  remote_prefix: string
}

interface MediaServer {
  id: string
  name: string
  server_type: 'plex' | 'jellyfin' | 'emby'
  base_url: string
  has_api_token: boolean
  allow_insecure_tls: boolean
  enabled: boolean
  notify_on_import: boolean
  notify_on_upgrade: boolean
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

const servers = ref<MediaServer[]>([])
const loading = ref(true)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

const showForm = ref(false)
const editingId = ref<string | null>(null)
const saving = ref(false)
const testing = ref(false)
const refreshingId = ref<string | null>(null)
const testResult = ref<TestResult | null>(null)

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
  server_type: 'plex' as 'plex' | 'jellyfin' | 'emby',
  base_url: '',
  api_token: '',
  allow_insecure_tls: false,
  enabled: true,
  notify_on_import: true,
  notify_on_upgrade: true,
  path_mappings: [] as PathMapping[],
})

const isPlex = computed(() => form.value.server_type === 'plex')

const selectedPlexServer = computed(
  () => plexServers.value.find((s) => s.machine_id === selectedPlexMachineId.value) ?? null,
)

const tokenLabel = computed(() =>
  form.value.server_type === 'plex' ? 'X-Plex-Token' : 'API Key',
)

const urlPlaceholder = computed(() =>
  form.value.server_type === 'plex' ? 'http://plex:32400' : 'http://jellyfin:8096',
)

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
    if (nextType !== 'plex') {
      resetPlexDiscovery()
    }
  },
)

onBeforeUnmount(() => {
  stopPlexPolling()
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
  error.value = null
  notice.value = null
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
    path_mappings: [],
  }
  showForm.value = true
}

function openEdit(srv: MediaServer) {
  editingId.value = srv.id
  testResult.value = null
  error.value = null
  notice.value = null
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
    path_mappings: srv.path_mappings.map((m) => ({ ...m })),
  }
  showForm.value = true
}

function closeForm() {
  stopPlexPolling()
  showForm.value = false
}

function parsePlexHostIp(uri: string): { display: string; isDockerBridge: boolean; isIpv6: boolean; isLanIpv4: boolean } {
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
  const tag = conn.relay ? 'Relay' : conn.local ? (info.isDockerBridge ? 'Docker/Local' : 'Local') : 'Remote'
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
  error.value = null
  notice.value = null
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
        error.value = 'Plex sign-in timed out. Please try again.'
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
            notice.value = `Signed in to Plex — found ${res.servers.length} server(s).`
          } else {
            notice.value =
              'Signed in to Plex, but no Plex Media Servers were advertised on your account. You can still enter your Server URL manually.'
          }
        }
      } catch (err) {
        stopPlexPolling()
        error.value = err instanceof ApiError ? err.displayMessage() : 'Plex sign-in failed'
      } finally {
        pollInFlight = false
      }
    }, 2000)
  } catch (err) {
    stopPlexPolling()
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to start Plex sign-in'
  }
}

function addMapping() {
  form.value.path_mappings.push({ local_prefix: '/data/media', remote_prefix: '/media' })
}

function removeMapping(idx: number) {
  form.value.path_mappings.splice(idx, 1)
}

async function testFormConnection() {
  testing.value = true
  error.value = null
  notice.value = null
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
    notice.value = `Connected to ${res.server_name} (v${res.server_version}) — found ${res.libraries.length} library section(s).`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Connection test failed'
  } finally {
    testing.value = false
  }
}

async function saveServer() {
  saving.value = true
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
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save media server'
  } finally {
    saving.value = false
  }
}

async function deleteServer(srv: MediaServer) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/media-servers/${srv.id}`, { method: 'DELETE' })
    notice.value = `Removed "${srv.name}".`
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete media server'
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
    error.value = err instanceof ApiError ? err.displayMessage() : `Refresh failed for ${srv.name}`
    await load()
  } finally {
    refreshingId.value = null
  }
}

function serverLabel(t: string): string {
  if (t === 'plex') return 'Plex'
  if (t === 'jellyfin') return 'Jellyfin'
  if (t === 'emby') return 'Emby'
  return t
}

onMounted(load)
</script>

<template>
  <div class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="min-w-0">
        <p class="text-sm text-muted-foreground">
          Connect Plex, Jellyfin, or Emby to automatically trigger targeted library scans after imports and upgrades.
        </p>
      </div>
      <Button size="sm" class="shrink-0" @click="openCreate">
        <Plus class="size-4" />
        Add Media Server
      </Button>
    </div>

    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 px-3.5 py-2.5 text-sm text-destructive"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      class="rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3.5 py-2.5 text-sm text-emerald-300"
    >
      {{ notice }}
    </div>

    <!-- Add / Edit Form -->
    <Card v-if="showForm">
      <CardHeader class="p-4 sm:p-6">
        <CardTitle class="text-base">
          {{ editingId ? 'Edit Media Server' : 'Add Media Server' }}
        </CardTitle>
        <CardDescription>
          API tokens are encrypted at rest with ChaCha20-Poly1305 and sent only via request headers.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label for="ms-type">Server Type</Label>
            <select
              id="ms-type"
              v-model="form.server_type"
              class="flex h-10 w-full rounded-md border border-input bg-background px-3 py-1 text-base shadow-xs focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring sm:h-9 sm:text-sm"
            >
              <option value="plex">Plex Media Server</option>
              <option value="jellyfin">Jellyfin</option>
              <option value="emby">Emby</option>
            </select>
          </div>
          <div class="space-y-1.5">
            <Label for="ms-name">Display Name</Label>
            <Input
              id="ms-name"
              v-model="form.name"
              class="text-base sm:text-sm"
              placeholder="Living Room Plex"
            />
          </div>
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
                Sign in with your Plex.tv account to authenticate automatically and discover your servers.
              </p>
            </div>
            <div class="flex flex-wrap items-center gap-2 shrink-0">
              <Button
                v-if="!plexPolling"
                type="button"
                size="sm"
                :variant="plexDiscoveryToken ? 'outline' : 'default'"
                @click="startPlexSignIn"
              >
                <ExternalLink class="size-3.5" />
                {{ plexDiscoveryToken || editingId ? 'Re-authenticate with Plex' : 'Sign in with Plex' }}
              </Button>
              <Button
                v-else
                type="button"
                size="sm"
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
              class="inline-flex items-center gap-1 font-medium text-foreground underline underline-offset-4"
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
                class="flex items-start justify-between gap-2 rounded-md border p-2.5 text-left transition-colors"
                :class="
                  selectedPlexMachineId === srv.machine_id
                    ? 'border-primary bg-primary/10'
                    : 'border-border bg-background/60 hover:bg-muted/40'
                "
                @click="selectDiscoveredPlexServer(srv)"
              >
                <div class="min-w-0 flex-1 space-y-0.5">
                  <div class="flex flex-wrap items-center gap-1.5">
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
            <div class="flex flex-wrap items-center justify-between gap-2">
              <Label for="plex-connection-select" class="text-xs font-medium text-muted-foreground">
                Connection Endpoint ({{ groupedPlexConnections.all.length }} discovered)
              </Label>
            </div>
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

          <div class="flex items-center justify-between pt-0.5">
            <button
              type="button"
              class="inline-flex items-center gap-1.5 text-xs text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
              @click="showManualPlexToken = !showManualPlexToken"
            >
              <KeyRound class="size-3" />
              {{ showManualPlexToken ? 'Hide manual X-Plex-Token' : 'Enter X-Plex-Token manually instead' }}
            </button>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div class="space-y-1.5" :class="{ 'sm:col-span-2': isPlex && !showManualPlexToken }">
            <Label for="ms-url">Server URL</Label>
            <Input
              id="ms-url"
              v-model="form.base_url"
              class="text-base sm:text-sm"
              :placeholder="urlPlaceholder"
            />
            <p v-if="isPlex" class="text-xs text-muted-foreground">
              Pick a discovered endpoint above or override with your internal URL (e.g.
              <code class="font-mono">http://plex:32400</code>).
            </p>
          </div>
          <div v-if="!isPlex || showManualPlexToken" class="space-y-1.5">
            <Label for="ms-token">{{ tokenLabel }}</Label>
            <Input
              id="ms-token"
              v-model="form.api_token"
              type="password"
              class="text-base sm:text-sm"
              :placeholder="editingId ? 'Leave blank to keep stored token' : 'Paste token'"
            />
          </div>
        </div>

        <div class="flex flex-wrap gap-5 pt-1 text-sm">
          <label class="inline-flex items-center gap-2 cursor-pointer">
            <input v-model="form.enabled" type="checkbox" class="rounded border-input" />
            <span>Enabled</span>
          </label>
          <label class="inline-flex items-center gap-2 cursor-pointer">
            <input v-model="form.notify_on_import" type="checkbox" class="rounded border-input" />
            <span>Refresh on Import</span>
          </label>
          <label class="inline-flex items-center gap-2 cursor-pointer">
            <input v-model="form.notify_on_upgrade" type="checkbox" class="rounded border-input" />
            <span>Refresh on Upgrade / Rename</span>
          </label>
          <label class="inline-flex items-center gap-2 cursor-pointer">
            <input v-model="form.allow_insecure_tls" type="checkbox" class="rounded border-input" />
            <span>Allow Self-Signed TLS</span>
          </label>
        </div>

        <!-- Optional Path Mappings -->
        <div class="space-y-2 rounded-md border bg-muted/20 p-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="min-w-0">
              <p class="text-xs font-medium">Path Mappings (Optional)</p>
              <p class="text-xs text-muted-foreground">
                Map Marquee's local path prefix to the mount path inside Plex/Jellyfin for targeted partial scans.
              </p>
            </div>
            <Button size="sm" variant="outline" type="button" class="shrink-0" @click="addMapping">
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
              aria-label="Remove path mapping"
              @click="removeMapping(idx)"
            >
              <Trash2 class="size-3.5 text-muted-foreground" />
            </Button>
          </div>
        </div>

        <!-- Discovered Libraries Preview -->
        <div
          v-if="testResult"
          class="space-y-2 rounded-md border border-emerald-500/30 bg-emerald-500/5 p-3 text-xs"
        >
          <p class="font-medium text-emerald-300">
            {{ testResult.server_name }} · v{{ testResult.server_version }}
          </p>
          <div v-if="testResult.libraries.length > 0" class="flex flex-wrap gap-1.5">
            <Badge v-for="lib in testResult.libraries" :key="lib.id" variant="secondary">
              {{ lib.name }} ({{ lib.media_type }})
            </Badge>
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-end gap-2 pt-2">
          <Button variant="outline" size="sm" :disabled="testing" @click="testFormConnection">
            {{ testing ? 'Testing…' : 'Test Connection' }}
          </Button>
          <Button variant="ghost" size="sm" @click="closeForm">Cancel</Button>
          <Button size="sm" :disabled="saving" @click="saveServer">
            {{ saving ? 'Saving…' : editingId ? 'Save Changes' : 'Add Server' }}
          </Button>
        </div>
      </CardContent>
    </Card>

    <!-- Configured Servers List -->
    <Card>
      <CardHeader class="p-4 sm:p-6">
        <CardTitle class="text-base">Connected Media Servers</CardTitle>
        <CardDescription>
          When a file is imported or renamed, Marquee notifies enabled servers in the background.
        </CardDescription>
      </CardHeader>
      <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
        <p v-if="loading" class="text-sm text-muted-foreground">Loading media servers…</p>
        <div
          v-else-if="servers.length === 0"
          class="flex flex-col items-center justify-center gap-2 rounded-md border border-dashed py-10 text-center"
        >
          <Tv class="size-8 text-muted-foreground/60" />
          <p class="text-sm font-medium">No media servers connected yet</p>
          <p class="max-w-md text-xs text-muted-foreground">
            Add your Plex, Jellyfin, or Emby server so newly imported movies and episodes appear instantly.
          </p>
        </div>
        <div v-else class="divide-y rounded-md border">
          <div
            v-for="srv in servers"
            :key="srv.id"
            class="flex flex-wrap items-center justify-between gap-3 p-3.5"
          >
            <div class="min-w-0 flex-1 space-y-1">
              <div class="flex flex-wrap items-center gap-2">
                <span class="font-medium text-sm">{{ srv.name }}</span>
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
              </div>
              <p class="break-all font-mono text-xs text-muted-foreground">{{ srv.base_url }}</p>
              <div class="flex flex-wrap items-center gap-3 text-xs text-muted-foreground">
                <span v-if="srv.server_name">
                  {{ srv.server_name }}<template v-if="srv.server_version"> v{{ srv.server_version }}</template>
                </span>
                <span>Import: {{ srv.notify_on_import ? 'On' : 'Off' }}</span>
                <span>Upgrade: {{ srv.notify_on_upgrade ? 'On' : 'Off' }}</span>
                <span v-if="srv.path_mappings.length > 0">
                  {{ srv.path_mappings.length }} path mapping(s)
                </span>
              </div>
              <p v-if="srv.last_error" class="text-xs text-destructive">{{ srv.last_error }}</p>
            </div>
            <div class="flex items-center gap-1.5 shrink-0">
              <Button
                size="sm"
                variant="outline"
                :disabled="refreshingId === srv.id"
                @click="refreshNow(srv)"
              >
                <RefreshCw class="size-3.5" :class="{ 'animate-spin': refreshingId === srv.id }" />
                Refresh
              </Button>
              <Button
                size="sm"
                variant="ghost"
                :aria-label="`Edit ${srv.name}`"
                @click="openEdit(srv)"
              >
                <Pencil class="size-3.5" />
              </Button>
              <Button
                size="sm"
                variant="ghost"
                :aria-label="`Delete ${srv.name}`"
                @click="deleteServer(srv)"
              >
                <Trash2 class="size-3.5 text-destructive" />
              </Button>
            </div>
          </div>
        </div>
      </CardContent>
    </Card>
  </div>
</template>

<script setup lang="ts">
import {
  Check,
  ChevronDown,
  ChevronRight,
  ExternalLink,
  Eye,
  EyeOff,
  FlaskConical,
  KeyRound,
  Plus,
  RefreshCw,
  Server,
  Trash2,
  X,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'

const { t } = useI18n()

export type MediaServerType = 'plex' | 'jellyfin' | 'emby'

export interface MediaServerPathMapping {
  local_prefix: string
  remote_prefix: string
}

export interface MediaServerModalItem {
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
  path_mappings: MediaServerPathMapping[]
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

const serverTypeOptions = computed<
  { value: MediaServerType; label: string; subtitle: string }[]
>(() => [
  { value: 'plex', label: 'Plex Media Server', subtitle: t('mediaServerModal.plexSubtitle') },
  { value: 'jellyfin', label: 'Jellyfin', subtitle: t('mediaServerModal.jellyfinSubtitle') },
  { value: 'emby', label: 'Emby', subtitle: t('mediaServerModal.embySubtitle') },
])

const props = withDefaults(
  defineProps<{
    open: boolean
    server?: MediaServerModalItem | null
    initialType?: MediaServerType
  }>(),
  {
    server: null,
    initialType: 'plex',
  },
)

const emit = defineEmits<{
  close: []
  saved: [message: string]
  tested: []
}>()

const saving = ref(false)
const testing = ref(false)
const modalError = ref<string | null>(null)
const modalNotice = ref<string | null>(null)
const testResult = ref<TestResult | null>(null)
const showToken = ref(false)
const showTriggersSection = ref(false)
const showAdvancedSection = ref(false)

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
  path_mappings: [] as MediaServerPathMapping[],
})

const editingId = computed(() => props.server?.id ?? null)
const isPlex = computed(() => form.value.server_type === 'plex')

const selectedPlexServer = computed(
  () => plexServers.value.find((s) => s.machine_id === selectedPlexMachineId.value) ?? null,
)

const tokenLabel = computed(() =>
  form.value.server_type === 'plex' ? 'X-Plex-Token' : t('mediaServerModal.apiKey'),
)

const urlPlaceholder = computed(() => {
  if (form.value.server_type === 'plex') return 'http://plex:32400'
  if (form.value.server_type === 'emby') return 'http://emby:8096'
  return 'http://jellyfin:8096'
})

const triggersSummary = computed(() => {
  if (!form.value.enabled) return t('mediaServerModal.triggersDisabled')
  const count = [
    form.value.notify_on_import,
    form.value.notify_on_upgrade,
    form.value.notify_on_rename,
    form.value.notify_on_delete,
  ].filter(Boolean).length
  return t('mediaServerModal.triggersActiveSummary', { count })
})

const advancedSummary = computed(() => {
  const parts: string[] = []
  if (form.value.path_mappings.length > 0) {
    parts.push(
      t(
        'mediaServerModal.pathMappingCount',
        { count: form.value.path_mappings.length },
        form.value.path_mappings.length,
      ),
    )
  }
  if (form.value.allow_insecure_tls) {
    parts.push(t('mediaServerModal.selfSignedTls'))
  }
  return parts.length > 0 ? parts.join(' · ') : t('mediaServerModal.defaults')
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

function initForm() {
  testResult.value = null
  modalError.value = null
  modalNotice.value = null
  showToken.value = false
  resetPlexDiscovery()

  if (props.server) {
    const srv = props.server
    showTriggersSection.value =
      !srv.enabled ||
      !srv.notify_on_import ||
      !srv.notify_on_upgrade ||
      !srv.notify_on_rename ||
      !srv.notify_on_delete
    showAdvancedSection.value = srv.path_mappings.length > 0 || srv.allow_insecure_tls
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
  } else {
    showTriggersSection.value = false
    showAdvancedSection.value = false
    form.value = {
      name: '',
      server_type: props.initialType ?? 'plex',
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
  }
}

watch(
  () => [props.open, props.server?.id, props.initialType],
  () => {
    if (props.open) initForm()
    else stopPlexPolling()
  },
  { immediate: true },
)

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

function closeModal() {
  if (saving.value) return
  stopPlexPolling()
  emit('close')
}

function onKeyDown(e: KeyboardEvent) {
  if (e.key === 'Escape' && props.open && !saving.value) {
    closeModal()
  }
}

onMounted(() => {
  if (typeof window !== 'undefined') window.addEventListener('keydown', onKeyDown)
})

onBeforeUnmount(() => {
  stopPlexPolling()
  if (typeof window !== 'undefined') window.removeEventListener('keydown', onKeyDown)
})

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

  if (conn.local && conn.protocol === 'https') score += 10
  if (!conn.local && conn.protocol !== 'https') score += 10
  return score
}

function formatPlexConnectionLabel(conn: DiscoveredPlexConnection): string {
  const info = parsePlexHostIp(conn.uri)
  const tag = conn.relay
    ? t('mediaServerModal.connTagRelay')
    : conn.local
      ? info.isDockerBridge
        ? t('mediaServerModal.connTagDockerLocal')
        : t('mediaServerModal.connTagLocal')
      : t('mediaServerModal.connTagRemote')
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
        modalError.value = t('mediaServerModal.plexTimedOut')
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
            modalNotice.value = t(
              'mediaServerModal.plexSignedInFound',
              { count: res.servers.length },
              res.servers.length,
            )
          } else {
            modalNotice.value = t('mediaServerModal.plexSignedInNone')
          }
        }
      } catch (err) {
        stopPlexPolling()
        modalError.value = formatApiError(err, 'mediaServerModal.plexSignInFailed')
      } finally {
        pollInFlight = false
      }
    }, 2000)
  } catch (err) {
    stopPlexPolling()
    modalError.value = formatApiError(err, 'mediaServerModal.plexStartFailed')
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
  if (testing.value || saving.value) return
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
    modalNotice.value = t(
      'mediaServerModal.testConnectedNotice',
      { name: res.server_name, version: res.server_version, count: res.libraries.length },
      res.libraries.length,
    )
    if (editingId.value) {
      emit('tested')
    }
  } catch (err) {
    modalError.value = formatApiError(err, 'mediaServerModal.testFailed')
  } finally {
    testing.value = false
  }
}

async function saveServer() {
  if (saving.value || testing.value) return
  saving.value = true
  modalError.value = null
  modalNotice.value = null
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
      emit('saved', t('mediaServerModal.updatedNotice', { name: form.value.name }))
    } else {
      await apiFetch('/api/v1/media-servers', {
        method: 'POST',
        body: JSON.stringify(payload),
      })
      emit('saved', t('mediaServerModal.addedNotice', { name: form.value.name }))
    }
    stopPlexPolling()
    emit('close')
  } catch (err) {
    modalError.value = formatApiError(err, 'mediaServerModal.saveFailed')
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <div
    v-if="open"
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-3 backdrop-blur-xs sm:p-4"
    role="dialog"
    aria-modal="true"
    :aria-label="editingId ? t('mediaServerModal.editTitle') : t('mediaServerModal.addTitle')"
  >
    <div
      class="flex max-h-[90dvh] w-full max-w-2xl flex-col overflow-hidden rounded-lg border bg-background shadow-xl"
    >
      <!-- Pinned Header -->
      <div class="flex items-start justify-between gap-3 border-b px-4 py-3.5 sm:px-6">
        <div class="min-w-0">
          <h2 class="text-base font-semibold">
            {{ editingId ? t('mediaServerModal.editTitle') : t('mediaServerModal.addTitle') }}
          </h2>
          <p class="mt-0.5 text-xs text-muted-foreground">
            {{ t('mediaServerModal.description') }}
          </p>
        </div>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          class="size-10 shrink-0 p-0 sm:size-8"
          :aria-label="t('mediaServerModal.closeAria')"
          :disabled="saving"
          @click="closeModal"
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
          <Label>{{ t('mediaServerModal.serverType') }}</Label>
          <div class="grid grid-cols-1 gap-2 sm:grid-cols-3">
            <button
              v-for="opt in serverTypeOptions"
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
          <Label for="ms-name">{{ t('mediaServerModal.displayName') }}</Label>
          <Input
            id="ms-name"
            v-model="form.name"
            class="text-base sm:text-sm"
            :placeholder="t('mediaServerModal.displayNamePlaceholder')"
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
                <p class="text-sm font-medium">{{ t('mediaServerModal.plexSignInTitle') }}</p>
                <Badge v-if="plexDiscoveryToken" variant="success">
                  <Check class="mr-1 size-3" />
                  {{ t('mediaServerModal.signedIn') }}
                </Badge>
              </div>
              <p class="text-xs text-muted-foreground">
                {{ t('mediaServerModal.plexSignInDescription') }}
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
                    ? t('mediaServerModal.reauthPlex')
                    : t('mediaServerModal.signInPlex')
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
                {{ t('common.cancel') }}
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
              <span>{{ t('mediaServerModal.waitingPlexAuth') }}</span>
            </div>
            <a
              v-if="plexAuthUrl"
              :href="plexAuthUrl"
              target="_blank"
              rel="noopener noreferrer"
              class="inline-flex min-h-8 items-center gap-1 font-medium text-foreground underline underline-offset-4"
            >
              {{ t('mediaServerModal.openPlexSignInPage') }}
              <ExternalLink class="size-3" />
            </a>
          </div>

          <!-- Discovered Servers List -->
          <div v-if="plexServers.length > 0" class="space-y-2">
            <p class="text-xs font-medium text-muted-foreground">{{ t('mediaServerModal.discoveredPlexServers') }}</p>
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
                  {{ srv.owned ? t('mediaServerModal.owned') : t('mediaServerModal.shared') }}
                </Badge>
              </button>
            </div>
          </div>

          <!-- Discovered Connection Endpoints -->
          <div
            v-if="selectedPlexServer && groupedPlexConnections.all.length > 0"
            class="space-y-1.5"
          >
            <Label for="plex-connection-select" class="text-xs font-medium text-muted-foreground">
              {{ t('mediaServerModal.connectionEndpoint', { count: groupedPlexConnections.all.length }) }}
            </Label>
            <select
              id="plex-connection-select"
              v-model="selectedPlexConnectionValue"
              class="flex h-10 w-full rounded-md border border-input bg-background px-3 py-1 text-base shadow-xs focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring sm:h-9 sm:text-sm"
            >
              <option v-if="selectedPlexConnectionValue === '__custom__'" value="__custom__">
                {{ t('mediaServerModal.customUrlOption') }}
              </option>
              <optgroup v-if="groupedPlexConnections.local.length > 0" :label="t('mediaServerModal.groupLocalNetwork')">
                <option
                  v-for="conn in groupedPlexConnections.local"
                  :key="conn.uri"
                  :value="conn.uri"
                >
                  {{ formatPlexConnectionLabel(conn) }}
                </option>
              </optgroup>
              <optgroup v-if="groupedPlexConnections.remote.length > 0" :label="t('mediaServerModal.groupRemote')">
                <option
                  v-for="conn in groupedPlexConnections.remote"
                  :key="conn.uri"
                  :value="conn.uri"
                >
                  {{ formatPlexConnectionLabel(conn) }}
                </option>
              </optgroup>
              <optgroup v-if="groupedPlexConnections.relay.length > 0" :label="t('mediaServerModal.groupRelay')">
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
                  ? t('mediaServerModal.hideManualPlexToken')
                  : t('mediaServerModal.enterManualPlexToken')
              }}
            </Button>
          </div>
        </div>

        <!-- Server URL & Token -->
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <div class="space-y-1.5" :class="{ 'sm:col-span-2': isPlex && !showManualPlexToken }">
            <Label for="ms-url">{{ t('mediaServerModal.serverUrl') }}</Label>
            <Input
              id="ms-url"
              v-model="form.base_url"
              class="text-base sm:text-sm"
              :placeholder="urlPlaceholder"
              required
            />
            <p v-if="isPlex" class="text-xs text-muted-foreground">
              {{ t('mediaServerModal.plexUrlHintPrefix') }}
              <code class="font-mono">http://plex:32400</code>{{ t('mediaServerModal.plexUrlHintSuffix') }}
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
                :placeholder="editingId ? t('mediaServerModal.tokenPlaceholderKeep') : t('mediaServerModal.tokenPlaceholderPaste')"
              />
              <Button
                type="button"
                variant="outline"
                size="sm"
                class="size-10 shrink-0 p-0 sm:size-9"
                :aria-label="showToken ? t('mediaServerModal.hideTokenAria') : t('mediaServerModal.showTokenAria')"
                @click="showToken = !showToken"
              >
                <EyeOff v-if="showToken" class="size-4" />
                <Eye v-else class="size-4" />
              </Button>
            </div>
          </div>
        </div>

        <!-- Discovered Libraries Preview -->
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
              {{ t('mediaServerModal.detectedRemotePaths') }}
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
              {{ t('mediaServerModal.eventTriggersTitle') }}
            </span>
            <Badge variant="secondary" class="text-xs font-normal">
              {{ triggersSummary }}
            </Badge>
          </button>
          <div v-if="showTriggersSection" class="space-y-1 border-t px-3.5 py-3 text-sm">
            <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
              <input v-model="form.enabled" type="checkbox" class="size-4 rounded border-input" />
              <span>{{ t('mediaServerModal.enabled') }}</span>
            </label>
            <div class="grid grid-cols-1 gap-1 pt-1 sm:grid-cols-2">
              <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                <input
                  v-model="form.notify_on_import"
                  type="checkbox"
                  class="size-4 rounded border-input"
                />
                <span>{{ t('mediaServerModal.refreshOnImport') }}</span>
              </label>
              <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                <input
                  v-model="form.notify_on_upgrade"
                  type="checkbox"
                  class="size-4 rounded border-input"
                />
                <span>{{ t('mediaServerModal.refreshOnUpgrade') }}</span>
              </label>
              <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                <input
                  v-model="form.notify_on_rename"
                  type="checkbox"
                  class="size-4 rounded border-input"
                />
                <span>{{ t('mediaServerModal.refreshOnRename') }}</span>
              </label>
              <label class="flex min-h-10 cursor-pointer items-center gap-2.5 sm:min-h-8">
                <input
                  v-model="form.notify_on_delete"
                  type="checkbox"
                  class="size-4 rounded border-input"
                />
                <span>{{ t('mediaServerModal.refreshOnDelete') }}</span>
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
              {{ t('mediaServerModal.pathMappingsAndTls') }}
            </span>
            <Badge variant="secondary" class="text-xs font-normal">
              {{ advancedSummary }}
            </Badge>
          </button>
          <div v-if="showAdvancedSection" class="space-y-4 border-t px-3.5 py-3">
            <div class="space-y-2.5">
              <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
                <div class="min-w-0">
                  <p class="text-xs font-medium">{{ t('mediaServerModal.pathMappingsOptional') }}</p>
                  <p class="text-xs text-muted-foreground">
                    {{ t('mediaServerModal.pathMappingsDescription') }}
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
                  {{ t('mediaServerModal.addMapping') }}
                </Button>
              </div>
              <div
                v-for="(mapping, idx) in form.path_mappings"
                :key="idx"
                class="grid grid-cols-1 items-center gap-2 sm:grid-cols-[1fr_1fr_auto]"
              >
                <Input
                  v-model="mapping.local_prefix"
                  :aria-label="t('mediaServerModal.localPrefixAria')"
                  class="text-base sm:text-sm"
                  :placeholder="t('mediaServerModal.localPrefixPlaceholder')"
                />
                <Input
                  v-model="mapping.remote_prefix"
                  :aria-label="t('mediaServerModal.remotePrefixAria')"
                  class="text-base sm:text-sm"
                  :placeholder="t('mediaServerModal.remotePrefixPlaceholder')"
                />
                <Button
                  size="sm"
                  variant="ghost"
                  type="button"
                  class="size-10 p-0 sm:size-8"
                  :aria-label="t('mediaServerModal.removePathMappingAria')"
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
                  <span class="block font-medium">{{ t('mediaServerModal.allowSelfSignedTls') }}</span>
                  <span class="block text-xs text-muted-foreground">
                    {{ t('mediaServerModal.allowSelfSignedTlsHint') }}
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
          {{ testing ? t('mediaServerModal.testing') : t('mediaServerModal.testConnection') }}
        </Button>
        <div class="flex flex-wrap items-center gap-2">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            class="h-10 sm:h-8"
            :disabled="saving"
            @click="closeModal"
          >
            {{ t('common.cancel') }}
          </Button>
          <Button
            type="submit"
            form="media-server-form"
            size="sm"
            class="h-10 sm:h-8"
            :disabled="saving || testing"
          >
            {{ saving ? t('common.saving') : editingId ? t('common.saveChanges') : t('mediaServerModal.addServer') }}
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>

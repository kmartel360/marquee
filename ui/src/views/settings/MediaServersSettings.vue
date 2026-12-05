<script setup lang="ts">
import { CircleCheck, CircleX, Pencil, Plus, RefreshCw, Trash2, Tv } from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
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

const tokenLabel = computed(() =>
  form.value.server_type === 'plex' ? 'X-Plex-Token' : 'API Key',
)

const urlPlaceholder = computed(() =>
  form.value.server_type === 'plex' ? 'http://192.168.1.10:32400' : 'http://192.168.1.10:8096',
)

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
    showForm.value = false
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
      <div>
        <h2 class="text-lg font-semibold tracking-tight">Media Servers</h2>
        <p class="text-sm text-muted-foreground">
          Connect Plex, Jellyfin, or Emby to automatically trigger targeted library scans after imports and upgrades.
        </p>
      </div>
      <Button size="sm" @click="openCreate">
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
      <CardHeader>
        <CardTitle class="text-base">
          {{ editingId ? 'Edit Media Server' : 'Add Media Server' }}
        </CardTitle>
        <CardDescription>
          API tokens are encrypted at rest with ChaCha20-Poly1305 and sent only via request headers.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label for="ms-name">Display Name</Label>
            <Input id="ms-name" v-model="form.name" placeholder="Living Room Plex" />
          </div>
          <div class="space-y-1.5">
            <Label for="ms-type">Server Type</Label>
            <select
              id="ms-type"
              v-model="form.server_type"
              class="flex h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-sm shadow-xs focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
            >
              <option value="plex">Plex Media Server</option>
              <option value="jellyfin">Jellyfin</option>
              <option value="emby">Emby</option>
            </select>
          </div>
        </div>

        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label for="ms-url">Server URL</Label>
            <Input id="ms-url" v-model="form.base_url" :placeholder="urlPlaceholder" />
          </div>
          <div class="space-y-1.5">
            <Label for="ms-token">{{ tokenLabel }}</Label>
            <Input
              id="ms-token"
              v-model="form.api_token"
              type="password"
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
          <div class="flex items-center justify-between gap-2">
            <div>
              <p class="text-xs font-medium">Path Mappings (Optional)</p>
              <p class="text-xs text-muted-foreground">
                Map Marquee's local path prefix to the mount path inside Plex/Jellyfin for targeted partial scans.
              </p>
            </div>
            <Button size="sm" variant="outline" type="button" @click="addMapping">
              <Plus class="size-3.5" />
              Add Mapping
            </Button>
          </div>
          <div
            v-for="(mapping, idx) in form.path_mappings"
            :key="idx"
            class="grid items-center gap-2 sm:grid-cols-[1fr_1fr_auto]"
          >
            <Input v-model="mapping.local_prefix" placeholder="Marquee path (e.g. /data/movies)" />
            <Input v-model="mapping.remote_prefix" placeholder="Server path (e.g. /movies)" />
            <Button size="sm" variant="ghost" type="button" @click="removeMapping(idx)">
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
          <Button variant="ghost" size="sm" @click="showForm = false">Cancel</Button>
          <Button size="sm" :disabled="saving" @click="saveServer">
            {{ saving ? 'Saving…' : editingId ? 'Save Changes' : 'Add Server' }}
          </Button>
        </div>
      </CardContent>
    </Card>

    <!-- Configured Servers List -->
    <Card>
      <CardHeader>
        <CardTitle class="text-base">Connected Media Servers</CardTitle>
        <CardDescription>
          When a file is imported or renamed, Marquee notifies enabled servers in the background.
        </CardDescription>
      </CardHeader>
      <CardContent>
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
            <div class="min-w-0 space-y-1">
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
              <p class="truncate font-mono text-xs text-muted-foreground">{{ srv.base_url }}</p>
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
            <div class="flex items-center gap-1.5">
              <Button
                size="sm"
                variant="outline"
                :disabled="refreshingId === srv.id"
                @click="refreshNow(srv)"
              >
                <RefreshCw class="size-3.5" :class="{ 'animate-spin': refreshingId === srv.id }" />
                Refresh
              </Button>
              <Button size="sm" variant="ghost" @click="openEdit(srv)">
                <Pencil class="size-3.5" />
              </Button>
              <Button size="sm" variant="ghost" @click="deleteServer(srv)">
                <Trash2 class="size-3.5 text-destructive" />
              </Button>
            </div>
          </div>
        </div>
      </CardContent>
    </Card>
  </div>
</template>

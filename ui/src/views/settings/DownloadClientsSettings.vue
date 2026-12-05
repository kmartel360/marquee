<script setup lang="ts">
import { Ban, Download, FolderSync, Plus, RefreshCw, Trash2 } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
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
  priority: number
  enabled: boolean
  add_paused: boolean
  ignore_tls_errors: boolean
  last_error: string | null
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

const activeTab = ref<'clients' | 'queue' | 'mappings'>('clients')
const clients = ref<DownloadClientItem[]>([])
const mappings = ref<RemoteMapping[]>([])
const blocklist = ref<BlocklistItem[]>([])
const queue = ref<QueueResponse | null>(null)
const loadingQueue = ref(false)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

// Add Client Form
const showAdd = ref(false)
const clientType = ref<'qbittorrent' | 'transmission' | 'deluge' | 'sabnzbd' | 'nzbget'>('qbittorrent')
const name = ref('qBittorrent')
const baseUrl = ref('http://192.168.0.19:8080')
const username = ref('admin')
const secret = ref('')
const catMovies = ref('marquee-movies')
const catTv = ref('marquee-tv')
const catAnime = ref('marquee-anime')
const priority = ref(1)
const addPaused = ref(false)
const ignoreTls = ref(false)
const testing = ref(false)

// Remote Path Mapping Form
const mapHost = ref('*')
const mapRemote = ref('/downloads')
const mapLocal = ref('/data/downloads')

const presets: Record<
  'qbittorrent' | 'transmission' | 'deluge' | 'sabnzbd' | 'nzbget',
  { label: string; port: number; needsUser: boolean; secretLabel: string }
> = {
  qbittorrent: { label: 'qBittorrent', port: 8080, needsUser: true, secretLabel: 'Password' },
  transmission: { label: 'Transmission', port: 9091, needsUser: true, secretLabel: 'Password' },
  deluge: { label: 'Deluge Web', port: 8112, needsUser: false, secretLabel: 'Web UI Password' },
  sabnzbd: { label: 'SABnzbd', port: 8080, needsUser: false, secretLabel: 'API Key' },
  nzbget: { label: 'NZBGet', port: 6789, needsUser: true, secretLabel: 'Control Password' },
}

function selectPreset(kind: 'qbittorrent' | 'transmission' | 'deluge' | 'sabnzbd' | 'nzbget') {
  clientType.value = kind
  name.value = presets[kind].label
  baseUrl.value = `http://192.168.0.19:${presets[kind].port}`
  username.value = presets[kind].needsUser ? (kind === 'nzbget' ? 'nzbget' : 'admin') : ''
  secret.value = ''
}

async function loadAll() {
  error.value = null
  try {
    const [c, m, b] = await Promise.all([
      apiFetch<DownloadClientItem[]>('/api/v1/downloads/clients'),
      apiFetch<RemoteMapping[]>('/api/v1/downloads/mappings'),
      apiFetch<BlocklistItem[]>('/api/v1/downloads/blocklist'),
    ])
    clients.value = c
    mappings.value = m
    blocklist.value = b
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load download clients'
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

onMounted(loadAll)

async function testFormClient() {
  testing.value = true
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{ message: string }>('/api/v1/downloads/clients/test', {
      method: 'POST',
      body: JSON.stringify({
        client_type: clientType.value,
        base_url: baseUrl.value,
        username: username.value || null,
        secret: secret.value || null,
        ignore_tls_errors: ignoreTls.value,
      }),
    })
    notice.value = res.message
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Connection test failed'
  } finally {
    testing.value = false
  }
}

async function saveClient() {
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/downloads/clients', {
      method: 'POST',
      body: JSON.stringify({
        name: name.value,
        client_type: clientType.value,
        base_url: baseUrl.value,
        username: username.value || null,
        secret: secret.value || null,
        category_movies: catMovies.value,
        category_tv: catTv.value,
        category_anime: catAnime.value,
        priority: Number(priority.value) || 1,
        add_paused: addPaused.value,
        ignore_tls_errors: ignoreTls.value,
      }),
    })
    showAdd.value = false
    secret.value = ''
    notice.value = 'Download client saved (credentials encrypted at rest).'
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save client'
  }
}

async function testExisting(id: string) {
  error.value = null
  notice.value = null
  try {
    const res = await apiFetch<{ message: string }>('/api/v1/downloads/clients/test', {
      method: 'POST',
      body: JSON.stringify({ id }),
    })
    notice.value = res.message
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Connection test failed'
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
  await apiFetch(`/api/v1/downloads/mappings/${id}`, { method: 'DELETE' })
  await loadAll()
}

async function removeQueue(item: QueueItem, blocklistItem: boolean) {
  error.value = null
  const params = new URLSearchParams({
    delete_files: 'false',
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
  await apiFetch(`/api/v1/downloads/blocklist/${id}`, { method: 'DELETE' })
  await loadAll()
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
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="text-lg font-semibold">Download Clients & Queue</h2>
        <p class="text-sm text-muted-foreground">
          Connect qBittorrent, Transmission, Deluge, SABnzbd, and NZBGet with encrypted credentials and Unraid/Docker Remote Path Mappings.
        </p>
      </div>
      <div class="flex flex-wrap gap-1.5">
        <Button
          size="sm"
          :variant="activeTab === 'clients' ? 'default' : 'outline'"
          @click="activeTab = 'clients'"
        >
          <Download class="mr-1.5 size-3.5" />
          Clients ({{ clients.length }})
        </Button>
        <Button
          size="sm"
          :variant="activeTab === 'queue' ? 'default' : 'outline'"
          @click="activeTab = 'queue'; refreshQueue()"
        >
          <RefreshCw class="mr-1.5 size-3.5" />
          Live Queue
        </Button>
        <Button
          size="sm"
          :variant="activeTab === 'mappings' ? 'default' : 'outline'"
          @click="activeTab = 'mappings'"
        >
          <FolderSync class="mr-1.5 size-3.5" />
          Path Mappings & Blocklist
        </Button>
      </div>
    </div>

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
      <div class="flex justify-end">
        <Button size="sm" @click="showAdd = !showAdd">
          <Plus class="mr-1.5 size-4" />
          Add Download Client
        </Button>
      </div>

      <Card v-if="showAdd">
        <CardHeader>
          <CardTitle class="text-base">Add Download Client</CardTitle>
          <CardDescription>Choose from the Core 5 Torrent & Usenet clients.</CardDescription>
        </CardHeader>
        <CardContent class="space-y-4">
          <div class="flex flex-wrap gap-1.5">
            <Button
              v-for="(info, key) in presets"
              :key="key"
              size="sm"
              :variant="clientType === key ? 'default' : 'outline'"
              @click="selectPreset(key)"
            >
              {{ info.label }}
            </Button>
          </div>

          <div class="grid gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label>Name</Label>
              <Input v-model="name" />
            </div>
            <div class="space-y-1.5">
              <Label>Base URL</Label>
              <Input v-model="baseUrl" placeholder="http://192.168.0.19:8080" />
            </div>
            <div v-if="presets[clientType].needsUser" class="space-y-1.5">
              <Label>Username</Label>
              <Input v-model="username" />
            </div>
            <div class="space-y-1.5">
              <Label>{{ presets[clientType].secretLabel }}</Label>
              <Input v-model="secret" type="password" placeholder="Encrypted at rest" />
            </div>
            <div class="space-y-1.5">
              <Label>Movies Category</Label>
              <Input v-model="catMovies" />
            </div>
            <div class="space-y-1.5">
              <Label>TV Category</Label>
              <Input v-model="catTv" />
            </div>
            <div class="space-y-1.5">
              <Label>Anime Category</Label>
              <Input v-model="catAnime" />
            </div>
            <div class="space-y-1.5">
              <Label>Priority (1 = highest)</Label>
              <Input v-model.number="priority" type="number" min="1" max="50" />
            </div>
          </div>

          <div class="flex flex-wrap gap-4 text-sm">
            <label class="flex items-center gap-2">
              <input v-model="addPaused" type="checkbox" class="rounded" />
              Add downloads paused
            </label>
            <label class="flex items-center gap-2">
              <input v-model="ignoreTls" type="checkbox" class="rounded" />
              Allow self-signed HTTPS certificate
            </label>
          </div>

          <div class="flex flex-wrap gap-2">
            <Button size="sm" variant="outline" :disabled="testing" @click="testFormClient">
              {{ testing ? 'Testing…' : 'Test Connection' }}
            </Button>
            <Button size="sm" @click="saveClient">Save Client</Button>
            <Button size="sm" variant="ghost" @click="showAdd = false">Cancel</Button>
          </div>
        </CardContent>
      </Card>

      <div
        v-if="clients.length === 0"
        class="rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground"
      >
        No download clients configured yet. Add qBittorrent, Transmission, Deluge, SABnzbd, or NZBGet to start grabbing releases.
      </div>

      <div v-else class="space-y-3">
        <Card v-for="c in clients" :key="c.id">
          <CardContent class="flex flex-wrap items-center justify-between gap-3 py-4">
            <div class="space-y-1">
              <div class="flex flex-wrap items-center gap-2 font-medium">
                {{ c.name }}
                <Badge variant="outline" class="uppercase text-[10px]">{{ c.client_type }}</Badge>
                <Badge variant="secondary" class="uppercase text-[10px]">{{ c.protocol }}</Badge>
                <span class="text-xs text-muted-foreground">Priority {{ c.priority }}</span>
              </div>
              <div class="font-mono text-xs text-muted-foreground">{{ c.base_url }}</div>
              <div class="text-xs text-muted-foreground">
                Categories: {{ c.category_movies }} / {{ c.category_tv }} / {{ c.category_anime }}
                <span v-if="c.last_error" class="text-destructive"> — {{ c.last_error }}</span>
              </div>
            </div>
            <div class="flex items-center gap-2">
              <Button size="sm" variant="outline" @click="testExisting(c.id)">Test</Button>
              <Button size="icon" variant="ghost" @click="removeClient(c.id)">
                <Trash2 class="size-4 text-muted-foreground" />
              </Button>
            </div>
          </CardContent>
        </Card>
      </div>
    </div>

    <!-- TAB 2: LIVE QUEUE -->
    <div v-if="activeTab === 'queue'" class="space-y-4">
      <div class="flex items-center justify-between">
        <div class="flex flex-wrap gap-2">
          <Badge
            v-for="ch in queue?.clients || []"
            :key="ch.client_id"
            :variant="ch.ok ? 'secondary' : 'destructive'"
          >
            {{ ch.client_name }}: {{ ch.ok ? `${ch.items_count} item(s)` : ch.error }}
          </Badge>
        </div>
        <Button size="sm" variant="outline" :disabled="loadingQueue" @click="refreshQueue">
          <RefreshCw class="mr-1.5 size-3.5" :class="{ 'animate-spin': loadingQueue }" />
          Refresh
        </Button>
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
              <Input v-model="mapHost" placeholder="* or 192.168.0.19" />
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

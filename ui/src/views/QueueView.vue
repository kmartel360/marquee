<script setup lang="ts">
import {
  TriangleAlert,
  Ban,
  CircleCheck,
  Download,
  RefreshCw,
  Search,
  Settings,
  Trash2,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import AppShell from '@/components/AppShell.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { ApiError, apiFetch } from '@/lib/api'
import { formatBytes, formatRelativeDate } from '@/lib/libraryView'

interface QueueClientStatus {
  client_id: string
  client_name: string
  ok: boolean
  items_count: number
  error: string | null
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
  clients: QueueClientStatus[]
  items: QueueItem[]
}

interface BlocklistItem {
  id: string
  protocol: string
  release_title: string
  reason: string
  created_at: string
}

const activeTab = ref<'active' | 'completed' | 'blocklist'>('active')
const queue = ref<QueueResponse | null>(null)
const blocklist = ref<BlocklistItem[]>([])
const loading = ref(false)
const autoRefresh = ref(true)
const search = ref('')
const clientFilter = ref('')
const error = ref<string | null>(null)
const notice = ref<string | null>(null)
const busyKey = ref<string | null>(null)

let pollTimer: ReturnType<typeof setInterval> | null = null

function isCompletedItem(item: QueueItem): boolean {
  const s = item.status.toLowerCase()
  return s === 'completed' || s === 'seeding' || s === 'complete' || (item.progress_pct >= 100 && s !== 'failed' && s !== 'error')
}

const allItems = computed(() => queue.value?.items ?? [])

const activeItems = computed(() => allItems.value.filter((i) => !isCompletedItem(i)))
const completedItems = computed(() => allItems.value.filter((i) => isCompletedItem(i)))

const visibleQueueItems = computed(() => {
  const base = activeTab.value === 'completed' ? completedItems.value : activeItems.value
  const q = search.value.trim().toLowerCase()
  return base.filter((item) => {
    if (clientFilter.value && item.client_id !== clientFilter.value) return false
    if (q && !item.title.toLowerCase().includes(q) && !(item.category || '').toLowerCase().includes(q)) {
      return false
    }
    return true
  })
})

const visibleBlocklist = computed(() => {
  const q = search.value.trim().toLowerCase()
  if (!q) return blocklist.value
  return blocklist.value.filter(
    (b) => b.release_title.toLowerCase().includes(q) || b.reason.toLowerCase().includes(q),
  )
})

const totalSpeedBps = computed(() =>
  activeItems.value.reduce((sum, i) => sum + (i.download_speed_bps || 0), 0),
)

function formatSpeed(bps: number): string {
  if (!bps || bps <= 0) return '0 B/s'
  return `${formatBytes(bps)}/s`
}

function formatEta(secs: number | null): string {
  if (secs == null || secs < 0 || secs > 86400 * 30) return '—'
  if (secs < 60) return `${secs}s`
  const mins = Math.floor(secs / 60)
  if (mins < 60) return `${mins}m ${secs % 60}s`
  const hrs = Math.floor(mins / 60)
  return `${hrs}h ${mins % 60}m`
}

function statusBadgeClass(status: string): string {
  const s = status.toLowerCase()
  if (s === 'failed' || s === 'error') return 'bg-destructive/15 text-destructive'
  if (s === 'completed' || s === 'seeding' || s === 'complete') return 'bg-emerald-500/15 text-emerald-400'
  if (s === 'paused' || s === 'queued') return 'bg-amber-500/15 text-amber-400'
  return 'bg-primary/15 text-primary'
}

async function loadAll(silent = false) {
  if (!silent) loading.value = true
  error.value = null
  try {
    const [qRes, blRes] = await Promise.all([
      apiFetch<QueueResponse>('/api/v1/downloads/queue'),
      apiFetch<BlocklistItem[]>('/api/v1/downloads/blocklist').catch(() => []),
    ])
    queue.value = qRes
    blocklist.value = blRes
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load download queue'
  } finally {
    if (!silent) loading.value = false
  }
}

async function removeItem(item: QueueItem, opts: { deleteFiles?: boolean; blocklist?: boolean } = {}) {
  const key = `${item.client_id}:${item.external_id}`
  busyKey.value = key
  error.value = null
  notice.value = null
  try {
    const params = new URLSearchParams()
    if (opts.deleteFiles) params.set('delete_files', 'true')
    if (opts.blocklist) {
      params.set('blocklist', 'true')
      params.set('release_title', item.title)
      params.set('reason', 'Removed from queue by user')
    }
    const qs = params.toString()
    await apiFetch(
      `/api/v1/downloads/queue/${encodeURIComponent(item.client_id)}/${encodeURIComponent(item.external_id)}${qs ? `?${qs}` : ''}`,
      { method: 'DELETE' },
    )
    notice.value = opts.blocklist
      ? `Removed & blocklisted "${item.title}".`
      : `Removed "${item.title}" from ${item.client_name}.`
    await loadAll(true)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove queue item'
  } finally {
    busyKey.value = null
  }
}

async function removeBlocklistEntry(entry: BlocklistItem) {
  busyKey.value = entry.id
  error.value = null
  try {
    await apiFetch(`/api/v1/downloads/blocklist/${encodeURIComponent(entry.id)}`, { method: 'DELETE' })
    blocklist.value = blocklist.value.filter((b) => b.id !== entry.id)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to remove blocklist entry'
  } finally {
    busyKey.value = null
  }
}

onMounted(() => {
  loadAll()
  pollTimer = setInterval(() => {
    if (autoRefresh.value) loadAll(true)
  }, 5000)
})

onBeforeUnmount(() => {
  if (pollTimer) clearInterval(pollTimer)
})
</script>

<template>
  <AppShell title="Downloads & Queue">
    <div class="w-full space-y-5">
      <!-- Top Header & Live Stats -->
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <div class="flex items-center gap-2">
            <h1 class="text-lg font-semibold tracking-tight">Downloads &amp; Queue</h1>
            <Badge variant="secondary" class="font-mono text-xs">
              {{ activeItems.length }} active
            </Badge>
            <Badge v-if="totalSpeedBps > 0" variant="secondary" class="font-mono text-xs text-emerald-400">
              ↓ {{ formatSpeed(totalSpeedBps) }}
            </Badge>
          </div>
          <p class="text-xs text-muted-foreground">
            Live queue across all configured download clients, completed transfers, and release blocklist.
          </p>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <label class="flex h-8 cursor-pointer items-center gap-1.5 rounded-md border bg-card px-2.5 text-xs">
            <input v-model="autoRefresh" type="checkbox" class="accent-primary" />
            <span>Auto-refresh (5s)</span>
          </label>
          <Button size="sm" variant="outline" class="h-8 text-xs" :disabled="loading" @click="loadAll()">
            <RefreshCw class="size-3.5" :class="{ 'animate-spin': loading }" />
            Refresh
          </Button>
          <RouterLink to="/settings/downloads">
            <Button size="sm" variant="secondary" class="h-8 text-xs">
              <Settings class="size-3.5" />
              Download Clients
            </Button>
          </RouterLink>
        </div>
      </div>

      <!-- Connected Client Health Strip -->
      <div v-if="queue && queue.clients.length > 0" class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          class="cursor-pointer rounded-md border px-2.5 py-1 text-xs transition-colors"
          :class="clientFilter === '' ? 'border-primary bg-primary text-primary-foreground font-medium' : 'bg-card hover:bg-accent'"
          @click="clientFilter = ''"
        >
          All Clients ({{ allItems.length }})
        </button>
        <button
          v-for="c in queue.clients"
          :key="c.client_id"
          type="button"
          class="flex cursor-pointer items-center gap-1.5 rounded-md border px-2.5 py-1 text-xs transition-colors"
          :class="clientFilter === c.client_id ? 'border-primary bg-accent font-medium' : 'bg-card hover:bg-accent/60'"
          :title="c.error || `${c.client_name}: ${c.items_count} item(s)`"
          @click="clientFilter = clientFilter === c.client_id ? '' : c.client_id"
        >
          <span class="size-2 rounded-full" :class="c.ok ? 'bg-emerald-400' : 'bg-destructive'" />
          <span>{{ c.client_name }}</span>
          <span class="font-mono text-muted-foreground">({{ c.items_count }})</span>
        </button>
      </div>

      <!-- Tabs + Search -->
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex items-center rounded-md border bg-card p-0.5 text-xs">
          <button
            type="button"
            class="flex cursor-pointer items-center gap-1.5 rounded px-3 py-1.5 transition-colors"
            :class="activeTab === 'active' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
            @click="activeTab = 'active'"
          >
            <Download class="size-3.5" />
            Downloading &amp; Queued
            <span class="font-mono opacity-80">({{ activeItems.length }})</span>
          </button>
          <button
            type="button"
            class="flex cursor-pointer items-center gap-1.5 rounded px-3 py-1.5 transition-colors"
            :class="activeTab === 'completed' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
            @click="activeTab = 'completed'"
          >
            <CircleCheck class="size-3.5" />
            Completed
            <span class="font-mono opacity-80">({{ completedItems.length }})</span>
          </button>
          <button
            type="button"
            class="flex cursor-pointer items-center gap-1.5 rounded px-3 py-1.5 transition-colors"
            :class="activeTab === 'blocklist' ? 'bg-primary font-medium text-primary-foreground' : 'text-muted-foreground hover:text-foreground'"
            @click="activeTab = 'blocklist'"
          >
            <Ban class="size-3.5" />
            Blocklist
            <span class="font-mono opacity-80">({{ blocklist.length }})</span>
          </button>
        </div>

        <div class="relative w-56 sm:w-72">
          <Search class="pointer-events-none absolute left-2.5 top-2.5 size-3.5 text-muted-foreground" />
          <Input v-model="search" placeholder="Filter queue or release…" class="h-8 pl-8 text-xs" />
        </div>
      </div>

      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-xs text-destructive"
      >
        {{ error }}
      </div>

      <div
        v-if="notice"
        class="rounded-md border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-400"
      >
        {{ notice }}
      </div>

      <!-- No Clients Configured -->
      <Card v-if="!loading && queue && queue.clients.length === 0 && activeTab !== 'blocklist'">
        <CardContent class="flex flex-col items-center justify-center py-14 text-center">
          <Download class="size-9 text-muted-foreground/50" />
          <h2 class="mt-3 text-sm font-medium">No download clients configured</h2>
          <p class="mt-1 max-w-sm text-xs text-muted-foreground">
            Connect qBittorrent, Transmission, Deluge, SABnzbd, or NZBGet in Settings to monitor live downloads and completed transfers here.
          </p>
          <RouterLink to="/settings/downloads" class="mt-4">
            <Button size="sm">Configure Download Clients</Button>
          </RouterLink>
        </CardContent>
      </Card>

      <!-- Active / Completed Queue Table -->
      <template v-else-if="activeTab === 'active' || activeTab === 'completed'">
        <div
          v-if="!loading && visibleQueueItems.length === 0"
          class="flex flex-col items-center justify-center rounded-lg border border-dashed py-14 text-center"
        >
          <CircleCheck v-if="activeTab === 'active'" class="size-8 text-muted-foreground/50" />
          <Download v-else class="size-8 text-muted-foreground/50" />
          <p class="mt-2.5 text-sm font-medium">
            {{ activeTab === 'active' ? 'Queue is empty' : 'No completed transfers' }}
          </p>
          <p class="mt-1 text-xs text-muted-foreground">
            {{ activeTab === 'active' ? 'All downloads have finished or nothing is currently queued.' : 'Completed and seeding items from your clients will appear here.' }}
          </p>
        </div>

        <div v-else class="space-y-2">
          <div
            v-for="item in visibleQueueItems"
            :key="`${item.client_id}:${item.external_id}`"
            class="rounded-lg border bg-card p-3.5 text-xs space-y-2.5"
          >
            <div class="flex flex-wrap items-start justify-between gap-3">
              <div class="min-w-0 flex-1 space-y-1">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="font-medium text-foreground break-all">{{ item.title }}</span>
                  <Badge variant="secondary" class="text-[10px] capitalize" :class="statusBadgeClass(item.status)">
                    {{ item.status }}
                  </Badge>
                  <Badge variant="outline" class="text-[10px]">{{ item.client_name }}</Badge>
                  <Badge v-if="item.category" variant="secondary" class="font-mono text-[10px]">
                    {{ item.category }}
                  </Badge>
                </div>
                <p v-if="item.error_message" class="flex items-center gap-1.5 text-destructive">
                  <TriangleAlert class="size-3.5 shrink-0" />
                  <span>{{ item.error_message }}</span>
                </p>
                <p v-else-if="item.mapped_output_path || item.remote_output_path" class="truncate font-mono text-[11px] text-muted-foreground">
                  {{ item.mapped_output_path || item.remote_output_path }}
                </p>
              </div>

              <div class="flex shrink-0 flex-wrap items-center gap-2">
                <div class="mr-2 text-right font-mono text-[11px] text-muted-foreground">
                  <div>{{ formatBytes(item.size_bytes - item.remaining_bytes) }} / {{ formatBytes(item.size_bytes) }}</div>
                  <div v-if="!isCompletedItem(item)">
                    {{ formatSpeed(item.download_speed_bps) }} · ETA {{ formatEta(item.eta_seconds) }}
                  </div>
                </div>
                <Button
                  size="sm"
                  variant="outline"
                  class="h-7 text-[11px]"
                  :disabled="busyKey === `${item.client_id}:${item.external_id}`"
                  title="Remove from client & blocklist release"
                  @click="removeItem(item, { deleteFiles: true, blocklist: true })"
                >
                  <Ban class="size-3" />
                  Blocklist
                </Button>
                <Button
                  size="icon"
                  variant="ghost"
                  class="size-7 text-destructive hover:text-destructive"
                  :disabled="busyKey === `${item.client_id}:${item.external_id}`"
                  title="Remove from queue"
                  @click="removeItem(item, { deleteFiles: false })"
                >
                  <Trash2 class="size-3.5" />
                </Button>
              </div>
            </div>

            <div class="flex items-center gap-3">
              <div class="h-1.5 flex-1 overflow-hidden rounded-full bg-muted">
                <div
                  class="h-full transition-all duration-300"
                  :class="
                    item.status.toLowerCase() === 'failed'
                      ? 'bg-destructive'
                      : isCompletedItem(item)
                        ? 'bg-emerald-400'
                        : 'bg-primary'
                  "
                  :style="{ width: `${Math.min(100, Math.max(0, item.progress_pct))}%` }"
                />
              </div>
              <span class="w-11 text-right font-mono text-[11px] text-muted-foreground">
                {{ Math.round(item.progress_pct) }}%
              </span>
            </div>
          </div>
        </div>
      </template>

      <!-- Blocklist Tab -->
      <template v-else>
        <div
          v-if="visibleBlocklist.length === 0"
          class="flex flex-col items-center justify-center rounded-lg border border-dashed py-14 text-center"
        >
          <Ban class="size-8 text-muted-foreground/50" />
          <p class="mt-2.5 text-sm font-medium">Blocklist is empty</p>
          <p class="mt-1 text-xs text-muted-foreground">
            Rejected or failed releases you blocklist will appear here so they are skipped in future searches.
          </p>
        </div>

        <div v-else class="divide-y rounded-lg border bg-card text-xs">
          <div
            v-for="entry in visibleBlocklist"
            :key="entry.id"
            class="flex items-center justify-between gap-3 px-4 py-3"
          >
            <div class="min-w-0 space-y-0.5">
              <div class="flex items-center gap-2">
                <span class="truncate font-medium">{{ entry.release_title }}</span>
                <Badge variant="outline" class="text-[10px] uppercase">{{ entry.protocol }}</Badge>
              </div>
              <p class="text-muted-foreground">
                {{ entry.reason }} · {{ formatRelativeDate(entry.created_at) }}
              </p>
            </div>
            <Button
              size="sm"
              variant="ghost"
              class="h-7 text-xs text-destructive hover:text-destructive"
              :disabled="busyKey === entry.id"
              @click="removeBlocklistEntry(entry)"
            >
              Remove
            </Button>
          </div>
        </div>
      </template>
    </div>
  </AppShell>
</template>

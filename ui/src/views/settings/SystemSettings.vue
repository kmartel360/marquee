<script setup lang="ts">
import {
  Activity,
  Archive,
  Copy,
  Download,
  FileText,
  Play,
  Radio,
  RefreshCw,
  RotateCcw,
  SlidersHorizontal,
  Sparkles,
  Upload,
} from 'lucide-vue-next'
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch, getBasePath } from '@/lib/api'

interface TaskItem {
  id: string
  name: string
  description: string
  interval_secs: number
  status: string
  last_run_at: string | null
  next_run_at: string
  last_message: string | null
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
}

interface BackupItem {
  filename: string
  size_bytes: number
  created_at: string
}

interface DiagnosticsPayload {
  configured_public_url: string | null
  configured_trusted_proxies: string[]
  observed_peer_ip: string
  resolved_client_ip: string
  matched_trusted_proxy: boolean
  observed_host: string | null
  observed_x_forwarded_host: string | null
  observed_x_forwarded_proto: string | null
  observed_x_forwarded_for: string | null
  observed_cf_connecting_ip?: string | null
  effective_scheme: string
  effective_origin: string | null
  detected_forward_auth_headers: Record<string, string>
  oidc_callback_url: string
  plex_callback_url: string
  suggestions: string[]
}

const tasks = ref<TaskItem[]>([])
const automation = ref<AutomationConfig | null>(null)
const savingAutomation = ref(false)
const backups = ref<BackupItem[]>([])
const logLines = ref<string[]>([])
const logsError = ref<string | null>(null)
const logLevel = ref('info')
const diag = ref<DiagnosticsPayload | null>(null)
const sseStatus = ref<'idle' | 'connected' | 'error'>('idle')
const confirmRestoreFilename = ref<string | null>(null)
const restoringBackup = ref(false)
const uploadInputEl = ref<HTMLInputElement | null>(null)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

let eventSource: EventSource | null = null

async function loadAll() {
  error.value = null
  logsError.value = null
  try {
    const [t, b, l, d, auto, lvl] = await Promise.all([
      apiFetch<TaskItem[]>('/api/v1/system/tasks'),
      apiFetch<BackupItem[]>('/api/v1/system/backups'),
      apiFetch<{ lines: string[] }>('/api/v1/system/logs?lines=100').catch((err) => {
        logsError.value =
          err instanceof ApiError && err.status === 403
            ? 'Viewing application logs requires the system.audit permission.'
            : err instanceof ApiError
              ? err.displayMessage()
              : 'Failed to load application logs.'
        return null
      }),
      apiFetch<DiagnosticsPayload>('/api/v1/system/diagnostics'),
      apiFetch<AutomationConfig>('/api/v1/settings/automation').catch(() => null),
      apiFetch<{ level: string }>('/api/v1/system/logs/level').catch(() => null),
    ])
    tasks.value = t
    backups.value = b
    logLines.value = l?.lines ?? []
    diag.value = d
    if (auto) automation.value = auto
    if (lvl?.level) logLevel.value = lvl.level
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load system data'
  }
}

onMounted(loadAll)

onBeforeUnmount(() => {
  eventSource?.close()
})

async function saveAutomation() {
  if (!automation.value) return
  savingAutomation.value = true
  notice.value = null
  error.value = null
  try {
    automation.value = await apiFetch<AutomationConfig>('/api/v1/settings/automation', {
      method: 'PUT',
      body: JSON.stringify(automation.value),
    })
    notice.value = 'Automation settings saved and scheduler intervals updated.'
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save automation settings'
  } finally {
    savingAutomation.value = false
  }
}

async function runTask(id: string) {
  notice.value = null
  try {
    const updated = await apiFetch<TaskItem>(`/api/v1/system/tasks/${id}/run`, { method: 'POST' })
    notice.value = `${updated.name}: ${updated.last_message ?? updated.status}`
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Task execution failed'
  }
}

async function createBackup() {
  notice.value = null
  try {
    const created = await apiFetch<BackupItem>('/api/v1/system/backups', { method: 'POST' })
    notice.value = `Backup created: ${created.filename}`
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Backup creation failed'
  }
}

async function restoreBackup(filename: string) {
  notice.value = null
  error.value = null
  restoringBackup.value = true
  try {
    const res = await apiFetch<{ restored_settings: number; total_records?: number }>(
      `/api/v1/system/backups/${encodeURIComponent(filename)}/restore`,
      { method: 'POST' },
    )
    confirmRestoreFilename.value = null
    const total = res.total_records ?? res.restored_settings
    notice.value = `Restored ${total} record(s) (${res.restored_settings} settings) from ${filename}.`
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Backup restore failed'
  } finally {
    restoringBackup.value = false
  }
}

async function onUploadBackupFile(ev: Event) {
  const input = ev.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  notice.value = null
  error.value = null
  restoringBackup.value = true
  try {
    const text = await file.text()
    const res = await apiFetch<{ restored_settings: number; total_records?: number }>(
      '/api/v1/system/backups/restore',
      { method: 'POST', body: text },
    )
    const total = res.total_records ?? res.restored_settings
    notice.value = `Restored ${total} record(s) (${res.restored_settings} settings) from ${file.name}.`
    await loadAll()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Backup upload restore failed'
  } finally {
    restoringBackup.value = false
    input.value = ''
  }
}

async function updateLogLevel() {
  try {
    await apiFetch('/api/v1/system/logs/level', {
      method: 'PUT',
      body: JSON.stringify({ level: logLevel.value }),
    })
    notice.value = `Runtime log level set to ${logLevel.value.toUpperCase()} (resets on restart).`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to update log level'
  }
}

function testSse() {
  eventSource?.close()
  eventSource = null
  sseStatus.value = 'idle'
  const es = new EventSource(`${getBasePath()}/api/v1/events`)
  eventSource = es
  es.addEventListener('connected', () => {
    sseStatus.value = 'connected'
    es.close()
    if (eventSource === es) eventSource = null
  })
  es.onerror = () => {
    sseStatus.value = 'error'
    es.close()
    if (eventSource === es) eventSource = null
  }
}

function copyText(text: string) {
  navigator.clipboard?.writeText(text)
}
</script>

<template>
  <div class="space-y-6">
    <div
      v-if="notice"
      class="rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-300"
    >
      {{ notice }}
    </div>
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
    >
      {{ error }}
    </div>

    <!-- Proxy & Auth Diagnostics -->
    <Card v-if="diag">
      <CardHeader class="flex-row items-center justify-between">
        <div>
          <CardTitle class="flex items-center gap-2">
            <Activity class="size-4" />
            Proxy &amp; Auth Diagnostics
          </CardTitle>
          <CardDescription>Live inspection of how Marquee sees your current request.</CardDescription>
        </div>
        <div class="flex gap-2">
          <Button size="sm" variant="outline" @click="testSse">
            <Radio class="size-3.5" />
            Test SSE
            <Badge v-if="sseStatus === 'connected'" variant="success" class="ml-1 text-[10px]">OK</Badge>
            <Badge v-else-if="sseStatus === 'error'" variant="destructive" class="ml-1 text-[10px]">Err</Badge>
          </Button>
          <Button size="sm" variant="outline" @click="loadAll">
            <RefreshCw class="size-3.5" />
            Refresh
          </Button>
        </div>
      </CardHeader>
      <CardContent class="space-y-4">
        <div
          v-for="(s, idx) in diag.suggestions"
          :key="idx"
          class="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-300"
        >
          {{ s }}
        </div>

        <div class="grid gap-3 sm:grid-cols-3 text-xs">
          <div class="rounded-lg border bg-background/50 p-3">
            <div class="text-muted-foreground">TCP Peer IP</div>
            <div class="mt-1 flex flex-wrap items-center gap-2 font-mono">
              {{ diag.observed_peer_ip }}
              <Badge :variant="diag.matched_trusted_proxy ? 'success' : 'secondary'" class="text-[10px]">
                {{ diag.matched_trusted_proxy ? 'Trusted Proxy' : 'Direct / Untrusted' }}
              </Badge>
            </div>
          </div>
          <div class="rounded-lg border bg-background/50 p-3">
            <div class="text-muted-foreground">Resolved Client IP</div>
            <div class="mt-1 font-mono">{{ diag.resolved_client_ip }}</div>
          </div>
          <div class="rounded-lg border bg-background/50 p-3">
            <div class="text-muted-foreground">Effective Origin ({{ diag.effective_scheme }})</div>
            <div class="mt-1 font-mono break-all">{{ diag.effective_origin || '(unknown)' }}</div>
          </div>
        </div>

        <div class="rounded-lg border bg-background/50 p-3 text-xs space-y-1.5">
          <div class="font-medium text-muted-foreground">Observed Proxy &amp; Forward-Auth Headers</div>
          <div class="grid gap-x-4 gap-y-1 sm:grid-cols-2 font-mono text-[11px]">
            <div><span class="text-muted-foreground">Host:</span> {{ diag.observed_host || '—' }}</div>
            <div><span class="text-muted-foreground">X-Forwarded-Host:</span> {{ diag.observed_x_forwarded_host || '—' }}</div>
            <div><span class="text-muted-foreground">X-Forwarded-Proto:</span> {{ diag.observed_x_forwarded_proto || '—' }}</div>
            <div><span class="text-muted-foreground">X-Forwarded-For:</span> {{ diag.observed_x_forwarded_for || '—' }}</div>
            <div><span class="text-muted-foreground">CF-Connecting-IP:</span> {{ diag.observed_cf_connecting_ip || '—' }}</div>
            <div>
              <span class="text-muted-foreground">Forward-Auth Headers:</span>
              {{
                Object.keys(diag.detected_forward_auth_headers || {}).length > 0
                  ? Object.keys(diag.detected_forward_auth_headers).join(', ')
                  : 'none'
              }}
            </div>
          </div>
        </div>

        <div class="space-y-2 text-xs">
          <div class="flex items-center justify-between rounded-md border bg-background/50 px-3 py-2">
            <div>
              <span class="text-muted-foreground">OIDC Callback URL: </span>
              <code class="font-mono">{{ diag.oidc_callback_url }}</code>
            </div>
            <Button size="sm" variant="ghost" @click="copyText(diag.oidc_callback_url)">
              <Copy class="size-3.5" />
            </Button>
          </div>
          <div class="flex items-center justify-between rounded-md border bg-background/50 px-3 py-2">
            <div>
              <span class="text-muted-foreground">Plex Forward URL: </span>
              <code class="font-mono">{{ diag.plex_callback_url }}</code>
            </div>
            <Button size="sm" variant="ghost" @click="copyText(diag.plex_callback_url)">
              <Copy class="size-3.5" />
            </Button>
          </div>
        </div>
      </CardContent>
    </Card>

    <!-- Automation Settings -->
    <Card v-if="automation">
      <CardHeader class="flex-row items-center justify-between">
        <div>
          <CardTitle class="flex items-center gap-2">
            <SlidersHorizontal class="size-4" />
            Automation &amp; Backpressure
          </CardTitle>
          <CardDescription>
            Control Completed Download Handling, RSS Sync, and bounded Missing/Upgrade Sweeps.
          </CardDescription>
        </div>
        <Button size="sm" :disabled="savingAutomation" @click="saveAutomation">
          {{ savingAutomation ? 'Saving…' : 'Save Automation' }}
        </Button>
      </CardHeader>
      <CardContent class="space-y-4 text-xs">
        <div class="grid gap-4 sm:grid-cols-3">
          <div class="space-y-2 rounded-lg border bg-background/50 p-3">
            <label class="flex cursor-pointer items-center gap-2 font-medium">
              <input v-model="automation.cdh_enabled" type="checkbox" class="accent-primary" />
              Completed Download Handling
            </label>
            <div class="grid grid-cols-2 gap-2">
              <div class="space-y-1">
                <Label class="text-[11px]">Poll Interval (sec)</Label>
                <Input v-model.number="automation.cdh_interval_secs" type="number" min="15" max="3600" class="h-8 text-base sm:text-sm" />
              </div>
              <div class="space-y-1">
                <Label class="text-[11px]">Max Import Retries</Label>
                <Input v-model.number="automation.max_import_retries" type="number" min="1" max="20" class="h-8 text-base sm:text-sm" />
              </div>
            </div>
            <label class="flex cursor-pointer items-center gap-2 text-muted-foreground">
              <input v-model="automation.auto_fallback_on_failure" type="checkbox" class="accent-primary" />
              1× fallback search on failure
            </label>
          </div>

          <div class="space-y-2 rounded-lg border bg-background/50 p-3">
            <label class="flex cursor-pointer items-center gap-2 font-medium">
              <input v-model="automation.rss_enabled" type="checkbox" class="accent-primary" />
              RSS Sync
            </label>
            <div class="space-y-1">
              <Label class="text-[11px]">Poll Interval (sec)</Label>
              <Input v-model.number="automation.rss_interval_secs" type="number" min="60" max="86400" class="h-8 text-base sm:text-sm" />
            </div>
          </div>

          <div class="space-y-2 rounded-lg border bg-background/50 p-3">
            <label class="flex cursor-pointer items-center gap-2 font-medium">
              <input v-model="automation.sweep_enabled" type="checkbox" class="accent-primary" />
              Missing Sweep
            </label>
            <label class="flex cursor-pointer items-center gap-2 text-xs text-muted-foreground">
              <input v-model="automation.upgrade_sweep_enabled" type="checkbox" class="accent-primary" />
              Upgrade Sweep (Opt-in — hunts higher-quality replacements for existing files)
            </label>
            <div class="grid grid-cols-2 gap-2">
              <div class="space-y-1">
                <Label class="text-[11px]">Interval (sec)</Label>
                <Input v-model.number="automation.sweep_interval_secs" type="number" min="300" max="604800" class="h-8 text-base sm:text-sm" />
              </div>
              <div class="space-y-1">
                <Label class="text-[11px]">Batch Size</Label>
                <Input v-model.number="automation.sweep_batch_size" type="number" min="1" max="100" class="h-8 text-base sm:text-sm" />
              </div>
              <div class="space-y-1">
                <Label class="text-[11px]">Cooldown (hrs)</Label>
                <Input v-model.number="automation.sweep_cooldown_hours" type="number" min="0" max="168" class="h-8 text-base sm:text-sm" />
              </div>
              <div class="space-y-1">
                <Label class="text-[11px]">Max Active Queue</Label>
                <Input v-model.number="automation.max_active_downloads" type="number" min="1" max="500" class="h-8 text-base sm:text-sm" />
              </div>
              <div class="space-y-1 col-span-2 sm:col-span-1">
                <Label class="text-[11px]">Max Grabs / Hour</Label>
                <Input v-model.number="automation.max_auto_grabs_per_hour" type="number" min="1" max="500" class="h-8 text-base sm:text-sm" />
              </div>
            </div>
          </div>
        </div>
      </CardContent>
    </Card>

    <!-- Scheduled Tasks -->
    <Card>
      <CardHeader>
        <CardTitle>Scheduled Tasks</CardTitle>
      </CardHeader>
      <CardContent class="divide-y text-sm">
        <div v-for="t in tasks" :key="t.id" class="flex items-center justify-between gap-4 py-3">
          <div>
            <div class="flex items-center gap-2 font-medium">
              {{ t.name }}
              <Badge variant="outline" class="text-[10px] uppercase">{{ t.status }}</Badge>
              <span class="font-mono text-[11px] font-normal text-muted-foreground">every {{ t.interval_secs }}s</span>
            </div>
            <p class="text-xs text-muted-foreground">{{ t.description }}</p>
            <p v-if="t.last_message" class="mt-0.5 font-mono text-xs text-muted-foreground">
              {{ t.last_message }}
            </p>
          </div>
          <Button size="sm" variant="outline" @click="runTask(t.id)">
            <Play class="size-3.5" />
            Run Now
          </Button>
        </div>
      </CardContent>
    </Card>

    <!-- Backups -->
    <Card>
      <CardHeader class="flex flex-col gap-3 space-y-0 sm:flex-row sm:items-center sm:justify-between">
        <div class="min-w-0 space-y-1">
          <CardTitle class="flex items-center gap-2">
            <Archive class="size-4" />
            Full Config Backups
          </CardTitle>
          <CardDescription>
            Full JSON snapshots (settings, users, roles, libraries, download clients, indexers, media servers, notifications, and quality profiles) stored in <code>$CONFIG_DIR/backups/</code>.
          </CardDescription>
        </div>
        <div class="flex shrink-0 flex-wrap gap-2">
          <input
            ref="uploadInputEl"
            type="file"
            accept=".json,application/json"
            class="hidden"
            @change="onUploadBackupFile"
          />
          <Button
            size="sm"
            variant="outline"
            :disabled="restoringBackup"
            @click="uploadInputEl?.click()"
          >
            <Upload class="size-3.5" />
            Upload &amp; Restore
          </Button>
          <Button size="sm" @click="createBackup">Create Backup</Button>
        </div>
      </CardHeader>
      <CardContent class="divide-y text-sm">
        <div v-for="b in backups" :key="b.filename" class="space-y-2 py-2.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <div class="font-mono text-xs break-all">{{ b.filename }}</div>
              <div class="text-xs text-muted-foreground">
                {{ b.size_bytes }} bytes · {{ new Date(b.created_at).toLocaleString() }}
              </div>
            </div>
            <div class="flex gap-2">
              <Button
                as="a"
                :href="`${getBasePath()}/api/v1/system/backups/${encodeURIComponent(b.filename)}/download`"
                size="sm"
                variant="outline"
              >
                <Download class="size-3.5" />
                Download
              </Button>
              <Button
                size="sm"
                variant="outline"
                :disabled="restoringBackup"
                @click="confirmRestoreFilename = b.filename"
              >
                <RotateCcw class="size-3.5" />
                Restore
              </Button>
            </div>
          </div>
          <div
            v-if="confirmRestoreFilename === b.filename"
            class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-300"
          >
            <span>Restore configuration from <code>{{ b.filename }}</code>? Existing records present in this snapshot will be overwritten.</span>
            <div class="flex shrink-0 gap-2">
              <Button size="sm" variant="ghost" :disabled="restoringBackup" @click="confirmRestoreFilename = null">
                Cancel
              </Button>
              <Button size="sm" variant="destructive" :disabled="restoringBackup" @click="restoreBackup(b.filename)">
                {{ restoringBackup ? 'Restoring…' : 'Confirm Restore' }}
              </Button>
            </div>
          </div>
        </div>
        <p v-if="backups.length === 0" class="py-4 text-center text-xs text-muted-foreground">
          No backups yet. Click "Create Backup" to generate one.
        </p>
      </CardContent>
    </Card>

    <!-- Setup Wizard Re-launch -->
    <Card>
      <CardHeader class="flex flex-col gap-3 space-y-0 sm:flex-row sm:items-center sm:justify-between">
        <div class="min-w-0 space-y-1">
          <CardTitle class="flex items-center gap-2">
            <Sparkles class="size-4" />
            First-Run Setup Wizard
          </CardTitle>
          <CardDescription>
            Re-open the guided Quick or Full setup wizard anytime to configure TMDB, libraries, download clients, indexers, or media servers.
          </CardDescription>
        </div>
        <RouterLink to="/setup" class="shrink-0">
          <Button size="sm" variant="outline">Launch Setup Wizard</Button>
        </RouterLink>
      </CardHeader>
    </Card>

    <!-- Live Logs -->
    <Card>
      <CardHeader class="flex-row items-center justify-between">
        <div>
          <CardTitle class="flex items-center gap-2">
            <FileText class="size-4" />
            Application &amp; UI Logs
          </CardTitle>
          <CardDescription>
            Unified backend + browser error stream from marquee.log. Runtime log level changes reset on restart.
          </CardDescription>
        </div>
        <div class="flex items-center gap-2">
          <select
            v-model="logLevel"
            class="h-9 sm:h-8 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
            @change="updateLogLevel"
          >
            <option value="error">ERROR</option>
            <option value="warn">WARN</option>
            <option value="info">INFO</option>
            <option value="debug">DEBUG</option>
            <option value="trace">TRACE</option>
          </select>
          <Button as="a" :href="`${getBasePath()}/api/v1/system/logs/download`" size="sm" variant="outline">
            <Download class="size-3.5" />
            Download
          </Button>
        </div>
      </CardHeader>
      <CardContent>
        <p v-if="logsError" class="text-xs text-muted-foreground">
          {{ logsError }}
        </p>
        <pre
          v-else
          class="max-h-72 overflow-auto rounded-md border bg-background p-3 font-mono text-[11px] leading-relaxed text-muted-foreground"
        >{{ logLines.length > 0 ? logLines.join('\n') : 'No log lines recorded yet.' }}</pre>
      </CardContent>
    </Card>
  </div>
</template>

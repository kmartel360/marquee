<script setup lang="ts">
import {
  Activity,
  Archive,
  ArrowRight,
  Check,
  CircleCheck,
  Copy,
  Database,
  Download,
  FileText,
  HardDrive,
  Play,
  Radio,
  RefreshCw,
  RotateCcw,
  Search,
  Shield,
  SlidersHorizontal,
  Sparkles,
  Trash2,
  TriangleAlert,
  Upload,
} from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { ApiError, apiFetch, getBasePath } from '@/lib/api'
import { copyToClipboard } from '@/lib/clipboard'
import { formatDateTime } from '@/lib/format'
import { useAuthStore } from '@/stores/auth'

const { t, locale } = useI18n()

type SystemTabId = 'tasks' | 'backups' | 'logs' | 'diagnostics'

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
  malware_blocker_enabled?: boolean
  blocked_extensions?: string[]
  block_no_video_torrents?: boolean
  stalled_cleanup_enabled?: boolean
  max_stalled_mins?: number
  max_metadata_mins?: number
  protocol_preference?: string
  broadcast_pre_air_guard_enabled?: boolean
  cross_seed_webhook_url?: string | null
  has_cross_seed_api_key?: boolean
}

interface BackupItem {
  filename: string
  kind?: string
  size_bytes: number
  created_at: string
}

interface SystemStatusPayload {
  app: string
  version: string
  api_version: string
  database_engine: string
  read_only: boolean
  started_at: string
  uptime_seconds: number
  base_path: string
  openapi_url: string
}

interface HealthIssue {
  id: string
  source: string
  type: 'error' | 'warning' | string
  message: string
  action_url?: string | null
}

interface SystemHealthPayload {
  issues: HealthIssue[]
  error_count: number
  warning_count: number
}

interface DiskSpaceEntry {
  root_folder_id: string
  library_id: string
  library_name: string
  path: string
  label: string
  exists: boolean
  writable: boolean
  free_bytes: number | null
  total_bytes: number | null
}

interface RuntimeStorageInfo {
  config_dir: string
  database_engine: string
  secret_key_source: string
  postgres_key_warning: boolean
  loaded_ca_certs: string[]
  outbound_proxy_configured: boolean
}

const auth = useAuthStore()
const canManageBackups = computed(() => auth.hasPermission('system.users'))
const canViewLogs = computed(() => auth.hasPermission('system.audit'))

const activeTab = ref<SystemTabId>('tasks')
const loading = ref(true)
const loadedOnce = ref(false)
const tasks = ref<TaskItem[]>([])
const runningTasks = ref<Record<string, boolean>>({})
const automation = ref<AutomationConfig | null>(null)
const savingAutomation = ref(false)
const backups = ref<BackupItem[]>([])
const creatingBackup = ref(false)
const deletingBackup = ref<string | null>(null)
const confirmRestoreFilename = ref<string | null>(null)
const confirmDeleteBackup = ref<string | null>(null)
const pendingUploadFile = ref<File | null>(null)
const restoringBackup = ref(false)
const uploadInputEl = ref<HTMLInputElement | null>(null)

const logLines = ref<string[]>([])
const logsError = ref<string | null>(null)
const logLevel = ref('info')
const savedLogLevel = ref('info')
const updatingLogLevel = ref(false)
const logLineCount = ref(100)
const logFilter = ref('')
const refreshingLogs = ref(false)

const sysStatus = ref<SystemStatusPayload | null>(null)
const sysHealth = ref<SystemHealthPayload | null>(null)
const diskSpace = ref<DiskSpaceEntry[]>([])
const storageInfo = ref<RuntimeStorageInfo | null>(null)
const refreshingDiag = ref(false)
const sseStatus = ref<'idle' | 'connected' | 'error'>('idle')
const copiedKey = ref<string | null>(null)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

let eventSource: EventSource | null = null
let flashTimer: ReturnType<typeof setTimeout> | null = null
let copyTimer: ReturnType<typeof setTimeout> | null = null
let loadSeq = 0
let logSeq = 0

const tabs = computed<PageTabItem<SystemTabId>[]>(() => [
  { id: 'tasks', label: t('settingsSystem.tabTasks'), icon: SlidersHorizontal, count: tasks.value.length },
  { id: 'backups', label: t('settingsSystem.tabBackups'), icon: Archive, count: backups.value.length },
  { id: 'logs', label: t('settingsSystem.tabLogs'), icon: FileText },
  {
    id: 'diagnostics',
    label: t('settingsSystem.tabHealthStatus'),
    icon: Activity,
    count: sysHealth.value && sysHealth.value.issues.length > 0 ? sysHealth.value.issues.length : undefined,
  },
])

const filteredLogLines = computed(() => {
  const q = logFilter.value.trim().toLowerCase()
  if (!q) return logLines.value
  return logLines.value.filter((line) => line.toLowerCase().includes(q))
})

function formatInterval(secs: number): string {
  if (secs >= 86400 && secs % 86400 === 0) return `${secs / 86400}d`
  if (secs >= 3600 && secs % 3600 === 0) return `${secs / 3600}h`
  if (secs >= 60 && secs % 60 === 0) return `${secs / 60}m`
  return `${secs}s`
}

function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || bytes < 0) return '—'
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`
  if (bytes < 1024 * 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} GB`
  return `${(bytes / (1024 * 1024 * 1024 * 1024)).toFixed(2)} TB`
}

function formatUptime(secs: number): string {
  const days = Math.floor(secs / 86400)
  const hours = Math.floor((secs % 86400) / 3600)
  const mins = Math.floor((secs % 3600) / 60)
  if (days > 0) return `${days}d ${hours}h`
  if (hours > 0) return `${hours}h ${mins}m`
  return `${mins}m`
}

function diskUsedPct(entry: DiskSpaceEntry): number | null {
  if (entry.free_bytes == null || entry.total_bytes == null || entry.total_bytes <= 0) return null
  const used = Math.max(0, entry.total_bytes - entry.free_bytes)
  return Math.min(100, Math.round((used / entry.total_bytes) * 100))
}

function flash(msg: string) {
  notice.value = msg
  error.value = null
  if (flashTimer) clearTimeout(flashTimer)
  flashTimer = setTimeout(() => {
    if (notice.value === msg) notice.value = null
    flashTimer = null
  }, 4500)
}

async function fetchLogs() {
  if (!canViewLogs.value) {
    logsError.value = t('settingsSystem.logsForbidden')
    logLines.value = []
    return
  }
  const seq = ++logSeq
  logsError.value = null
  try {
    const res = await apiFetch<{ lines: string[] }>(`/api/v1/system/logs?lines=${logLineCount.value}`)
    if (seq !== logSeq) return
    logLines.value = res.lines ?? []
  } catch (err) {
    if (seq !== logSeq) return
    logsError.value =
      err instanceof ApiError && err.status === 403
        ? t('settingsSystem.logsForbidden')
        : formatApiError(err, t('settingsSystem.logsLoadFailed'))
    logLines.value = []
  }
}

async function loadTasks() {
  try {
    tasks.value = await apiFetch<TaskItem[]>('/api/v1/system/tasks')
  } catch (err) {
    error.value = formatApiError(err, t('settingsSystem.tasksRefreshFailed'))
  }
}

async function loadBackups() {
  try {
    backups.value = await apiFetch<BackupItem[]>('/api/v1/system/backups')
  } catch (err) {
    error.value = formatApiError(err, t('settingsSystem.backupsRefreshFailed'))
  }
}

async function loadAll() {
  const seq = ++loadSeq
  loading.value = true
  error.value = null
  try {
    const [taskList, b, statusRes, healthRes, diskRes, genRes, auto, lvl] = await Promise.all([
      apiFetch<TaskItem[]>('/api/v1/system/tasks'),
      apiFetch<BackupItem[]>('/api/v1/system/backups'),
      apiFetch<SystemStatusPayload>('/api/v1/system/status').catch(() => null),
      apiFetch<SystemHealthPayload>('/api/v1/system/health').catch(() => null),
      apiFetch<DiskSpaceEntry[]>('/api/v1/system/diskspace').catch(() => []),
      apiFetch<RuntimeStorageInfo>('/api/v1/settings/general').catch(() => null),
      apiFetch<AutomationConfig>('/api/v1/settings/automation').catch(() => null),
      canViewLogs.value
        ? apiFetch<{ level: string }>('/api/v1/system/logs/level').catch(() => null)
        : Promise.resolve(null),
      fetchLogs(),
    ])
    if (seq !== loadSeq) return
    tasks.value = taskList
    backups.value = b
    sysStatus.value = statusRes
    sysHealth.value = healthRes
    diskSpace.value = Array.isArray(diskRes) ? diskRes : []
    storageInfo.value = genRes
    if (auto) automation.value = auto
    if (lvl?.level) {
      logLevel.value = lvl.level
      savedLogLevel.value = lvl.level
    }
    loadedOnce.value = true
  } catch (err) {
    if (seq !== loadSeq) return
    error.value = formatApiError(err, t('settingsSystem.loadFailed'))
  } finally {
    if (seq === loadSeq) loading.value = false
  }
}

onMounted(loadAll)

onBeforeUnmount(() => {
  eventSource?.close()
  if (flashTimer) clearTimeout(flashTimer)
  if (copyTimer) clearTimeout(copyTimer)
})

function validateInt(val: unknown, label: string, min: number, max: number): number | null {
  if (typeof val !== 'number' || !Number.isFinite(val)) {
    error.value = t('settingsSystem.validateNumberRange', { label, min, max })
    return null
  }
  const rounded = Math.trunc(val)
  if (rounded < min || rounded > max) {
    error.value = t('settingsSystem.validateBetween', { label, min, max })
    return null
  }
  return rounded
}

async function saveAutomation() {
  if (!automation.value || savingAutomation.value) return
  notice.value = null
  error.value = null

  const a = automation.value
  const cdh_interval_secs = validateInt(a.cdh_interval_secs, t('settingsSystem.fieldCdhInterval'), 15, 3600)
  if (cdh_interval_secs === null) return
  const max_import_retries = validateInt(a.max_import_retries, t('settingsSystem.fieldMaxRetries'), 1, 20)
  if (max_import_retries === null) return
  const rss_interval_secs = validateInt(a.rss_interval_secs, t('settingsSystem.fieldRssInterval'), 60, 86400)
  if (rss_interval_secs === null) return
  const sweep_interval_secs = validateInt(a.sweep_interval_secs, t('settingsSystem.fieldSweepInterval'), 300, 604800)
  if (sweep_interval_secs === null) return
  const sweep_batch_size = validateInt(a.sweep_batch_size, t('settingsSystem.fieldSweepBatch'), 1, 100)
  if (sweep_batch_size === null) return
  const sweep_cooldown_hours = validateInt(a.sweep_cooldown_hours, t('settingsSystem.fieldSweepCooldown'), 0, 168)
  if (sweep_cooldown_hours === null) return
  const max_active_downloads = validateInt(a.max_active_downloads, t('settingsSystem.fieldMaxActive'), 1, 500)
  if (max_active_downloads === null) return
  const max_auto_grabs_per_hour = validateInt(a.max_auto_grabs_per_hour, t('settingsSystem.fieldMaxGrabs'), 1, 500)
  if (max_auto_grabs_per_hour === null) return

  savingAutomation.value = true
  try {
    automation.value = await apiFetch<AutomationConfig>('/api/v1/settings/automation', {
      method: 'PUT',
      body: JSON.stringify({
        ...a,
        cdh_interval_secs,
        max_import_retries,
        rss_interval_secs,
        sweep_interval_secs,
        sweep_batch_size,
        sweep_cooldown_hours,
        max_active_downloads,
        max_auto_grabs_per_hour,
      }),
    })
    flash(t('settingsSystem.automationSaved'))
    await loadTasks()
  } catch (err) {
    error.value = formatApiError(err, t('settingsSystem.automationSaveFailed'))
  } finally {
    savingAutomation.value = false
  }
}

async function runTask(id: string) {
  if (runningTasks.value[id]) return
  notice.value = null
  error.value = null
  runningTasks.value = { ...runningTasks.value, [id]: true }
  try {
    const updated = await apiFetch<TaskItem>(`/api/v1/system/tasks/${id}/run`, { method: 'POST' })
    flash(`${updated.name}: ${updated.last_message ?? updated.status}`)
    await loadTasks()
  } catch (err) {
    error.value = formatApiError(err, t('settingsSystem.taskRunFailed'))
  } finally {
    const next = { ...runningTasks.value }
    delete next[id]
    runningTasks.value = next
  }
}

async function createBackup() {
  if (creatingBackup.value) return
  notice.value = null
  error.value = null
  creatingBackup.value = true
  try {
    const created = await apiFetch<BackupItem>('/api/v1/system/backups', { method: 'POST' })
    flash(t('settingsSystem.backupCreated', { filename: created.filename }))
    await loadBackups()
  } catch (err) {
    error.value = formatApiError(err, t('settingsSystem.backupCreateFailed'))
  } finally {
    creatingBackup.value = false
  }
}

async function restoreBackup(filename: string) {
  if (restoringBackup.value) return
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
    flash(t('settingsSystem.backupRestored', { total, settings: res.restored_settings, filename }))
    await loadAll()
  } catch (err) {
    error.value = formatApiError(err, t('settingsSystem.backupRestoreFailed'))
  } finally {
    restoringBackup.value = false
  }
}

async function deleteBackup(filename: string) {
  if (deletingBackup.value) return
  notice.value = null
  error.value = null
  deletingBackup.value = filename
  try {
    await apiFetch(`/api/v1/system/backups/${encodeURIComponent(filename)}`, { method: 'DELETE' })
    confirmDeleteBackup.value = null
    flash(t('settingsSystem.backupDeleted', { filename }))
    await loadBackups()
  } catch (err) {
    error.value = formatApiError(err, t('settingsSystem.backupDeleteFailed'))
  } finally {
    deletingBackup.value = null
  }
}

function onSelectUploadBackup(ev: Event) {
  const input = ev.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  pendingUploadFile.value = file
  input.value = ''
}

async function confirmUploadRestore() {
  const file = pendingUploadFile.value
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
    pendingUploadFile.value = null
    const total = res.total_records ?? res.restored_settings
    flash(t('settingsSystem.backupRestored', { total, settings: res.restored_settings, filename: file.name }))
    await loadAll()
  } catch (err) {
    error.value = formatApiError(err, t('settingsSystem.backupUploadRestoreFailed'))
  } finally {
    restoringBackup.value = false
  }
}

async function refreshLogs() {
  refreshingLogs.value = true
  try {
    await fetchLogs()
  } finally {
    refreshingLogs.value = false
  }
}

async function refreshDiagnostics() {
  refreshingDiag.value = true
  error.value = null
  try {
    const [statusRes, healthRes, diskRes, genRes] = await Promise.all([
      apiFetch<SystemStatusPayload>('/api/v1/system/status').catch(() => null),
      apiFetch<SystemHealthPayload>('/api/v1/system/health').catch(() => null),
      apiFetch<DiskSpaceEntry[]>('/api/v1/system/diskspace').catch(() => []),
      apiFetch<RuntimeStorageInfo>('/api/v1/settings/general').catch(() => null),
    ])
    sysStatus.value = statusRes
    sysHealth.value = healthRes
    diskSpace.value = Array.isArray(diskRes) ? diskRes : []
    storageInfo.value = genRes
  } catch (err) {
    error.value = formatApiError(err, t('settingsSystem.diagnosticsRefreshFailed'))
  } finally {
    refreshingDiag.value = false
  }
}

async function updateLogLevel() {
  if (updatingLogLevel.value) return
  const nextLevel = logLevel.value
  const prevLevel = savedLogLevel.value
  error.value = null
  updatingLogLevel.value = true
  try {
    await apiFetch('/api/v1/system/logs/level', {
      method: 'PUT',
      body: JSON.stringify({ level: nextLevel }),
    })
    savedLogLevel.value = nextLevel
    flash(t('settingsSystem.logLevelUpdated', { level: nextLevel.toUpperCase() }))
  } catch (err) {
    logLevel.value = prevLevel
    error.value = formatApiError(err, t('settingsSystem.logLevelUpdateFailed'))
  } finally {
    updatingLogLevel.value = false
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

async function copyText(key: string, text: string) {
  const ok = await copyToClipboard(text)
  if (ok) {
    copiedKey.value = key
    if (copyTimer) clearTimeout(copyTimer)
    copyTimer = setTimeout(() => {
      if (copiedKey.value === key) copiedKey.value = null
      copyTimer = null
    }, 2000)
  } else {
    error.value = t('settingsSystem.copyFailed')
  }
}
</script>

<template>
  <div class="space-y-4">
    <!-- Loading / initial error states -->
    <div
      v-if="loading && !loadedOnce"
      class="flex items-center gap-2 rounded-lg border bg-card p-6 text-sm text-muted-foreground"
    >
      <RefreshCw class="size-4 animate-spin" />
      {{ t('settingsSystem.loading') }}
    </div>

    <div
      v-else-if="!loadedOnce && error"
      class="flex flex-col gap-3 rounded-lg border border-destructive/40 bg-destructive/10 p-4 text-sm text-destructive sm:flex-row sm:items-center sm:justify-between"
    >
      <span>{{ error }}</span>
      <Button size="sm" variant="outline" class="h-10 shrink-0 sm:h-8" @click="loadAll">
        <RefreshCw class="size-3.5" />
        {{ t('settingsSystem.retry') }}
      </Button>
    </div>

    <template v-if="loadedOnce">
      <PageTabs v-model="activeTab" :tabs="tabs" :aria-label="t('settingsSystem.tabsAria')" />

      <div
        v-if="notice"
        class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-700 dark:text-emerald-300"
      >
        <CircleCheck class="size-4 shrink-0" />
        {{ notice }}
      </div>
      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
      >
        {{ error }}
      </div>

      <!-- TAB 1: Tasks & Automation -->
      <div v-if="activeTab === 'tasks'" class="space-y-4">
        <Card v-if="automation">
          <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
            <div class="min-w-0 space-y-1">
              <CardTitle class="flex items-center gap-2 text-base">
                <SlidersHorizontal class="size-4 text-muted-foreground" />
                {{ t('settingsSystem.automationTitle') }}
              </CardTitle>
              <CardDescription>
                {{ t('settingsSystem.automationDesc') }}
              </CardDescription>
            </div>
            <Button
              size="sm"
              class="h-10 shrink-0 sm:h-8"
              :disabled="savingAutomation"
              @click="saveAutomation"
            >
              {{ savingAutomation ? t('common.saving') : t('settingsSystem.saveAutomation') }}
            </Button>
          </CardHeader>
          <CardContent class="space-y-4 p-4 pt-0 text-xs sm:p-6 sm:pt-0">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
              <div class="space-y-2.5 rounded-lg border bg-background/50 p-3">
                <label class="flex min-h-9 cursor-pointer items-center gap-2 font-medium sm:min-h-0">
                  <input v-model="automation.cdh_enabled" type="checkbox" class="size-4 accent-primary" />
                  {{ t('settingsSystem.cdhLabel') }}
                </label>
                <div class="grid grid-cols-2 gap-2">
                  <div class="space-y-1">
                    <Label for="auto-cdh-interval" class="text-[11px]">{{ t('settingsSystem.pollIntervalSec') }}</Label>
                    <Input
                      id="auto-cdh-interval"
                      v-model.number="automation.cdh_interval_secs"
                      type="number"
                      min="15"
                      max="3600"
                      class="h-10 text-base sm:h-8 sm:text-sm"
                    />
                  </div>
                  <div class="space-y-1">
                    <Label for="auto-max-retries" class="text-[11px]">{{ t('settingsSystem.maxImportRetries') }}</Label>
                    <Input
                      id="auto-max-retries"
                      v-model.number="automation.max_import_retries"
                      type="number"
                      min="1"
                      max="20"
                      class="h-10 text-base sm:h-8 sm:text-sm"
                    />
                  </div>
                </div>
                <label class="flex min-h-9 cursor-pointer items-center gap-2 text-muted-foreground sm:min-h-0">
                  <input v-model="automation.auto_fallback_on_failure" type="checkbox" class="size-4 accent-primary" />
                  {{ t('settingsSystem.fallbackSearchLabel') }}
                </label>
              </div>

              <div class="space-y-2.5 rounded-lg border bg-background/50 p-3">
                <label class="flex min-h-9 cursor-pointer items-center gap-2 font-medium sm:min-h-0">
                  <input v-model="automation.rss_enabled" type="checkbox" class="size-4 accent-primary" />
                  {{ t('settingsSystem.rssSyncLabel') }}
                </label>
                <div class="space-y-1">
                  <Label for="auto-rss-interval" class="text-[11px]">{{ t('settingsSystem.pollIntervalSec') }}</Label>
                  <Input
                    id="auto-rss-interval"
                    v-model.number="automation.rss_interval_secs"
                    type="number"
                    min="60"
                    max="86400"
                    class="h-10 text-base sm:h-8 sm:text-sm"
                  />
                </div>
              </div>

              <div class="space-y-2.5 rounded-lg border bg-background/50 p-3 sm:col-span-2 lg:col-span-1">
                <label class="flex min-h-9 cursor-pointer items-center gap-2 font-medium sm:min-h-0">
                  <input v-model="automation.sweep_enabled" type="checkbox" class="size-4 accent-primary" />
                  {{ t('settingsSystem.missingSweepLabel') }}
                </label>
                <label class="flex min-h-9 cursor-pointer items-center gap-2 text-xs text-muted-foreground sm:min-h-0">
                  <input v-model="automation.upgrade_sweep_enabled" type="checkbox" class="size-4 shrink-0 accent-primary" />
                  {{ t('settingsSystem.upgradeSweepLabel') }}
                </label>
                <div class="grid grid-cols-2 gap-2">
                  <div class="space-y-1">
                    <Label for="auto-sweep-interval" class="text-[11px]">{{ t('settingsSystem.intervalSec') }}</Label>
                    <Input
                      id="auto-sweep-interval"
                      v-model.number="automation.sweep_interval_secs"
                      type="number"
                      min="300"
                      max="604800"
                      class="h-10 text-base sm:h-8 sm:text-sm"
                    />
                  </div>
                  <div class="space-y-1">
                    <Label for="auto-sweep-batch" class="text-[11px]">{{ t('settingsSystem.batchSize') }}</Label>
                    <Input
                      id="auto-sweep-batch"
                      v-model.number="automation.sweep_batch_size"
                      type="number"
                      min="1"
                      max="100"
                      class="h-10 text-base sm:h-8 sm:text-sm"
                    />
                  </div>
                  <div class="space-y-1">
                    <Label for="auto-sweep-cooldown" class="text-[11px]">{{ t('settingsSystem.cooldownHrs') }}</Label>
                    <Input
                      id="auto-sweep-cooldown"
                      v-model.number="automation.sweep_cooldown_hours"
                      type="number"
                      min="0"
                      max="168"
                      class="h-10 text-base sm:h-8 sm:text-sm"
                    />
                  </div>
                  <div class="space-y-1">
                    <Label for="auto-max-active" class="text-[11px]">{{ t('settingsSystem.maxActiveQueue') }}</Label>
                    <Input
                      id="auto-max-active"
                      v-model.number="automation.max_active_downloads"
                      type="number"
                      min="1"
                      max="500"
                      class="h-10 text-base sm:h-8 sm:text-sm"
                    />
                  </div>
                  <div class="col-span-2 space-y-1 sm:col-span-1">
                    <Label for="auto-max-grabs" class="text-[11px]">{{ t('settingsSystem.maxGrabsHour') }}</Label>
                    <Input
                      id="auto-max-grabs"
                      v-model.number="automation.max_auto_grabs_per_hour"
                      type="number"
                      min="1"
                      max="500"
                      class="h-10 text-base sm:h-8 sm:text-sm"
                    />
                  </div>
                </div>
              </div>
            </div>
          </CardContent>
        </Card>

        <Card>
          <CardHeader class="p-4 sm:p-6">
            <CardTitle class="text-base">{{ t('settingsSystem.scheduledTasksTitle') }}</CardTitle>
            <CardDescription>
              {{ t('settingsSystem.scheduledTasksDesc') }}
            </CardDescription>
          </CardHeader>
          <CardContent class="divide-y p-4 pt-0 text-sm sm:p-6 sm:pt-0">
            <div
              v-for="task in tasks"
              :key="task.id"
              class="flex flex-col gap-2 py-3 sm:flex-row sm:items-center sm:justify-between sm:gap-4"
            >
              <div class="min-w-0 flex-1 space-y-0.5">
                <div class="flex flex-wrap items-center gap-2 font-medium">
                  <span>{{ task.name }}</span>
                  <Badge variant="outline" class="text-[10px] uppercase">{{ task.status }}</Badge>
                  <span class="font-mono text-[11px] font-normal text-muted-foreground">
                    {{ t('settingsSystem.everyInterval', { interval: formatInterval(task.interval_secs) }) }}
                  </span>
                </div>
                <p class="text-xs text-muted-foreground">{{ task.description }}</p>
                <p v-if="task.last_message" class="break-all font-mono text-xs text-muted-foreground">
                  {{ task.last_message }}
                </p>
              </div>
              <Button
                size="sm"
                variant="outline"
                class="h-10 shrink-0 sm:h-8"
                :disabled="Boolean(runningTasks[task.id])"
                @click="runTask(task.id)"
              >
                <RefreshCw v-if="runningTasks[task.id]" class="size-3.5 animate-spin" />
                <Play v-else class="size-3.5" />
                {{ runningTasks[task.id] ? t('settingsSystem.running') : t('settingsSystem.runNow') }}
              </Button>
            </div>
          </CardContent>
        </Card>
      </div>

      <!-- TAB 2: Backups & Setup -->
      <div v-else-if="activeTab === 'backups'" class="space-y-4">
        <Card>
          <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
            <div class="min-w-0 space-y-1">
              <CardTitle class="flex items-center gap-2 text-base">
                <Archive class="size-4 text-muted-foreground" />
                {{ t('settingsSystem.backupsTitle') }}
              </CardTitle>
              <CardDescription>
                {{ t('settingsSystem.backupsDescPrefix') }}
                <code class="font-mono">$CONFIG_DIR/backups/</code>{{ t('settingsSystem.backupsDescSuffix') }}
              </CardDescription>
            </div>
            <div v-if="canManageBackups" class="flex shrink-0 flex-wrap gap-2">
              <input
                ref="uploadInputEl"
                type="file"
                accept=".json,application/json"
                class="hidden"
                @change="onSelectUploadBackup"
              />
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="restoringBackup"
                @click="uploadInputEl?.click()"
              >
                <Upload class="size-3.5" />
                {{ t('settingsSystem.uploadAndRestore') }}
              </Button>
              <Button
                size="sm"
                class="h-10 sm:h-8"
                :disabled="creatingBackup"
                @click="createBackup"
              >
                {{ creatingBackup ? t('settingsSystem.creating') : t('settingsSystem.createBackup') }}
              </Button>
            </div>
          </CardHeader>

          <CardContent class="space-y-3 p-4 pt-0 text-sm sm:p-6 sm:pt-0">
            <!-- Pending Upload Confirmation -->
            <div
              v-if="pendingUploadFile"
              class="flex flex-col gap-3 rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-800 dark:text-amber-300 sm:flex-row sm:items-center sm:justify-between"
            >
              <span class="break-all">
                {{ t('settingsSystem.uploadConfirmPrefix') }}
                <code class="font-mono">{{ pendingUploadFile.name }}</code>
                {{ t('settingsSystem.uploadConfirmSuffix', { size: formatBytes(pendingUploadFile.size) }) }}
              </span>
              <div class="flex shrink-0 gap-2">
                <Button
                  size="sm"
                  variant="ghost"
                  class="h-9 sm:h-8"
                  :disabled="restoringBackup"
                  @click="pendingUploadFile = null"
                >
                  {{ t('common.cancel') }}
                </Button>
                <Button
                  size="sm"
                  variant="destructive"
                  class="h-9 sm:h-8"
                  :disabled="restoringBackup"
                  @click="confirmUploadRestore"
                >
                  {{ restoringBackup ? t('settingsSystem.restoring') : t('settingsSystem.confirmUploadRestore') }}
                </Button>
              </div>
            </div>

            <div class="divide-y">
              <div v-for="b in backups" :key="b.filename" class="space-y-2 py-3">
                <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
                  <div class="min-w-0 flex-1 space-y-0.5">
                    <div class="flex flex-wrap items-center gap-2">
                      <span class="break-all font-mono text-xs">{{ b.filename }}</span>
                      <Badge
                        v-if="b.kind === 'sqlite' || b.filename.endsWith('.sqlite')"
                        variant="outline"
                        class="border-sky-500/40 bg-sky-500/10 text-[10px] text-sky-700 dark:text-sky-400"
                      >
                        SQLite DB
                      </Badge>
                      <Badge v-else variant="secondary" class="text-[10px]">
                        Config JSON
                      </Badge>
                    </div>
                    <div class="text-xs text-muted-foreground tabular-nums">
                      {{ formatBytes(b.size_bytes) }} · {{ formatDateTime(b.created_at, undefined, locale) }}
                      <template v-if="b.kind === 'sqlite' || b.filename.endsWith('.sqlite')">
                        · Full database snapshot (download for offline restore)
                      </template>
                    </div>
                  </div>
                  <div v-if="canManageBackups && confirmDeleteBackup === b.filename" class="flex shrink-0 items-center gap-2">
                    <span class="text-xs font-medium text-destructive">{{ t('settingsSystem.deleteShortPrompt') }}</span>
                    <Button
                      size="sm"
                      variant="ghost"
                      class="h-9 sm:h-8"
                      :disabled="deletingBackup === b.filename"
                      @click="confirmDeleteBackup = null"
                    >
                      {{ t('common.cancel') }}
                    </Button>
                    <Button
                      size="sm"
                      variant="destructive"
                      class="h-9 sm:h-8"
                      :disabled="deletingBackup === b.filename"
                      @click="deleteBackup(b.filename)"
                    >
                      {{ deletingBackup === b.filename ? t('settingsSystem.deleting') : t('settingsSystem.confirm') }}
                    </Button>
                  </div>
                  <div v-else-if="canManageBackups" class="flex shrink-0 flex-wrap gap-2">
                    <Button
                      as="a"
                      :href="`${getBasePath()}/api/v1/system/backups/${encodeURIComponent(b.filename)}/download`"
                      size="sm"
                      variant="outline"
                      class="h-10 sm:h-8"
                    >
                      <Download class="size-3.5" />
                      {{ t('settingsSystem.download') }}
                    </Button>
                    <Button
                      v-if="b.kind !== 'sqlite' && !b.filename.endsWith('.sqlite')"
                      size="sm"
                      variant="outline"
                      class="h-10 sm:h-8"
                      :disabled="restoringBackup"
                      @click="confirmRestoreFilename = b.filename; confirmDeleteBackup = null"
                    >
                      <RotateCcw class="size-3.5" />
                      {{ t('settingsSystem.restore') }}
                    </Button>
                    <Button
                      size="icon"
                      variant="ghost"
                      class="size-10 sm:size-8"
                      :aria-label="t('settingsSystem.deleteBackupAria', { filename: b.filename })"
                      @click="confirmDeleteBackup = b.filename; confirmRestoreFilename = null"
                    >
                      <Trash2 class="size-4 text-destructive" />
                    </Button>
                  </div>
                </div>

                <div
                  v-if="confirmRestoreFilename === b.filename"
                  class="flex flex-col gap-2 rounded-md border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-800 dark:text-amber-300 sm:flex-row sm:items-center sm:justify-between"
                >
                  <span class="break-all">
                    {{ t('settingsSystem.restoreConfirmPrefix') }}
                    <code class="font-mono">{{ b.filename }}</code>{{ t('settingsSystem.restoreConfirmSuffix') }}
                  </span>
                  <div class="flex shrink-0 gap-2">
                    <Button
                      size="sm"
                      variant="ghost"
                      class="h-9 sm:h-8"
                      :disabled="restoringBackup"
                      @click="confirmRestoreFilename = null"
                    >
                      {{ t('common.cancel') }}
                    </Button>
                    <Button
                      size="sm"
                      variant="destructive"
                      class="h-9 sm:h-8"
                      :disabled="restoringBackup"
                      @click="restoreBackup(b.filename)"
                    >
                      {{ restoringBackup ? t('settingsSystem.restoring') : t('settingsSystem.confirmRestore') }}
                    </Button>
                  </div>
                </div>
              </div>

              <p v-if="backups.length === 0" class="py-6 text-center text-xs text-muted-foreground">
                {{ t('settingsSystem.noBackups') }}
              </p>
            </div>
          </CardContent>
        </Card>

        <!-- Setup Wizard Re-launch -->
        <Card>
          <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
            <div class="min-w-0 space-y-1">
              <CardTitle class="flex items-center gap-2 text-base">
                <Sparkles class="size-4 text-muted-foreground" />
                {{ t('settingsSystem.setupWizardTitle') }}
              </CardTitle>
              <CardDescription>
                {{ t('settingsSystem.setupWizardDesc') }}
              </CardDescription>
            </div>
            <Button as-child size="sm" variant="outline" class="h-10 shrink-0 sm:h-8">
              <RouterLink to="/setup">{{ t('settingsSystem.launchSetupWizard') }}</RouterLink>
            </Button>
          </CardHeader>
        </Card>
      </div>

      <!-- TAB 3: Logs -->
      <Card v-else-if="activeTab === 'logs'">
        <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex items-center gap-2 text-base">
              <FileText class="size-4 text-muted-foreground" />
              {{ t('settingsSystem.logsTitle') }}
            </CardTitle>
            <CardDescription>
              {{ t('settingsSystem.logsDesc') }}
            </CardDescription>
          </div>
          <div class="flex shrink-0 flex-wrap items-center gap-2">
            <select
              v-model="logLevel"
              :aria-label="t('settingsSystem.logLevelAria')"
              :disabled="updatingLogLevel"
              class="h-10 rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-xs"
              @change="updateLogLevel"
            >
              <option value="error">ERROR</option>
              <option value="warn">WARN</option>
              <option value="info">INFO</option>
              <option value="debug">DEBUG</option>
              <option value="trace">TRACE</option>
            </select>
            <Button
              v-if="canViewLogs"
              type="button"
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              :disabled="refreshingLogs"
              @click="refreshLogs"
            >
              <RefreshCw class="size-3.5" :class="{ 'animate-spin': refreshingLogs }" />
              {{ t('common.refresh') }}
            </Button>
            <Button
              v-if="canViewLogs"
              as="a"
              :href="`${getBasePath()}/api/v1/system/logs/download`"
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
            >
              <Download class="size-3.5" />
              {{ t('settingsSystem.download') }}
            </Button>
          </div>
        </CardHeader>
        <CardContent class="space-y-3 p-4 pt-0 sm:p-6 sm:pt-0">
          <p v-if="logsError" class="text-xs text-muted-foreground">
            {{ logsError }}
          </p>
          <template v-else>
            <div class="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <div class="relative min-w-0 flex-1 sm:max-w-xs">
                <Search class="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
                <Input
                  v-model="logFilter"
                  :aria-label="t('settingsSystem.filterLogsAria')"
                  :placeholder="t('settingsSystem.filterLogsPlaceholder')"
                  class="h-10 pl-8 text-base sm:h-8 sm:text-xs"
                />
              </div>
              <div class="flex flex-wrap items-center gap-2">
                <select
                  v-model.number="logLineCount"
                  :aria-label="t('settingsSystem.logLineCountAria')"
                  class="h-10 rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-xs"
                  @change="refreshLogs"
                >
                  <option :value="100">{{ t('settingsSystem.lastLines', { count: 100 }) }}</option>
                  <option :value="250">{{ t('settingsSystem.lastLines', { count: 250 }) }}</option>
                  <option :value="500">{{ t('settingsSystem.lastLines', { count: 500 }) }}</option>
                </select>
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  class="h-10 sm:h-8"
                  :disabled="filteredLogLines.length === 0"
                  @click="copyText('logs', filteredLogLines.join('\n'))"
                >
                  <Check v-if="copiedKey === 'logs'" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
                  <Copy v-else class="size-3.5" />
                  {{ copiedKey === 'logs' ? t('settingsSystem.copied') : t('settingsSystem.copy') }}
                </Button>
              </div>
            </div>

            <pre
              class="max-h-[28rem] overflow-auto rounded-md border bg-background p-3 font-mono text-[11px] leading-relaxed text-muted-foreground"
            >{{ filteredLogLines.length > 0 ? filteredLogLines.join('\n') : t('settingsSystem.noMatchingLogs') }}</pre>
          </template>
        </CardContent>
      </Card>

      <!-- TAB 4: Health & Status -->
      <div v-else-if="activeTab === 'diagnostics'" class="space-y-4">
        <Card>
          <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
            <div class="min-w-0 space-y-1">
              <CardTitle class="flex items-center gap-2 text-base">
                <Activity class="size-4 text-muted-foreground" />
                {{ t('settingsSystem.healthStatusTitle') }}
              </CardTitle>
              <CardDescription>{{ t('settingsSystem.healthStatusDesc') }}</CardDescription>
            </div>
            <div class="flex shrink-0 flex-wrap gap-2">
              <Button size="sm" variant="outline" class="h-10 sm:h-8" @click="testSse">
                <Radio class="size-3.5" />
                {{ t('settingsSystem.testSse') }}
                <Badge
                  v-if="sseStatus === 'connected'"
                  variant="secondary"
                  class="ml-1 bg-emerald-500/15 text-[10px] text-emerald-700 dark:text-emerald-400"
                >
                  {{ t('settingsSystem.sseOk') }}
                </Badge>
                <Badge v-else-if="sseStatus === 'error'" variant="destructive" class="ml-1 text-[10px]">
                  {{ t('settingsSystem.sseErr') }}
                </Badge>
              </Button>
              <Button
                size="sm"
                variant="outline"
                class="h-10 sm:h-8"
                :disabled="refreshingDiag"
                @click="refreshDiagnostics"
              >
                <RefreshCw class="size-3.5" :class="{ 'animate-spin': refreshingDiag }" />
                {{ t('common.refresh') }}
              </Button>
            </div>
          </CardHeader>
          <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
            <div v-if="sysStatus" class="grid grid-cols-1 gap-3 text-xs sm:grid-cols-2 lg:grid-cols-3">
              <div class="rounded-lg border bg-background/50 p-3">
                <div class="text-muted-foreground">{{ t('settingsSystem.versionLabel') }}</div>
                <div class="mt-1 font-mono text-sm font-medium">v{{ sysStatus.version }}</div>
              </div>
              <div class="rounded-lg border bg-background/50 p-3">
                <div class="text-muted-foreground">{{ t('settingsSystem.uptimeLabel') }}</div>
                <div class="mt-1 font-mono text-sm tabular-nums">{{ formatUptime(sysStatus.uptime_seconds) }}</div>
              </div>
              <div class="rounded-lg border bg-background/50 p-3 sm:col-span-2 lg:col-span-1">
                <div class="text-muted-foreground">{{ t('settingsSystem.writeModeLabel') }}</div>
                <div class="mt-1 flex items-center gap-2">
                  <Badge
                    :variant="sysStatus.read_only ? 'outline' : 'secondary'"
                    class="text-[10px]"
                    :class="
                      sysStatus.read_only
                        ? 'border-amber-500/40 bg-amber-500/10 text-amber-800 dark:text-amber-300'
                        : 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400'
                    "
                  >
                    {{ sysStatus.read_only ? t('settingsSystem.modeReadOnly') : t('settingsSystem.modeReadWrite') }}
                  </Badge>
                </div>
              </div>
            </div>

            <!-- Health Issues -->
            <div v-if="sysHealth" class="space-y-2">
              <div class="flex items-center justify-between gap-2 text-xs font-medium text-muted-foreground">
                <span>{{ t('settingsSystem.healthChecksHeading') }}</span>
                <Badge
                  v-if="sysHealth.issues.length === 0"
                  variant="secondary"
                  class="bg-emerald-500/15 text-[10px] text-emerald-700 dark:text-emerald-400"
                >
                  <CircleCheck class="mr-1 size-3" />
                  {{ t('settingsSystem.healthAllClear') }}
                </Badge>
              </div>
              <div v-if="sysHealth.issues.length > 0" class="divide-y rounded-md border text-xs">
                <div
                  v-for="issue in sysHealth.issues"
                  :key="issue.id"
                  class="flex flex-col gap-2 p-3 sm:flex-row sm:items-center sm:justify-between"
                >
                  <div class="min-w-0 flex-1 space-y-1">
                    <div class="flex flex-wrap items-center gap-1.5">
                      <Badge
                        :variant="issue.type === 'error' ? 'destructive' : 'outline'"
                        class="text-[10px] uppercase"
                        :class="
                          issue.type !== 'error'
                            ? 'border-amber-500/40 bg-amber-500/10 text-amber-800 dark:text-amber-300'
                            : ''
                        "
                      >
                        <TriangleAlert class="mr-1 size-3" />
                        {{ issue.type }}
                      </Badge>
                      <span class="font-mono text-[11px] text-muted-foreground">{{ issue.source }}</span>
                    </div>
                    <p class="wrap-anywhere text-foreground">{{ issue.message }}</p>
                  </div>
                  <Button
                    v-if="issue.action_url"
                    as-child
                    size="sm"
                    variant="outline"
                    class="h-9 shrink-0 self-start sm:h-7 sm:self-auto"
                  >
                    <RouterLink :to="issue.action_url">
                      {{ t('settingsSystem.inspectIssue') }}
                      <ArrowRight class="size-3" />
                    </RouterLink>
                  </Button>
                </div>
              </div>
            </div>
          </CardContent>
        </Card>

        <!-- Runtime & Storage (moved from Network & URLs) -->
        <Card v-if="storageInfo">
          <CardHeader class="p-4 sm:p-6">
            <CardTitle class="flex items-center gap-2 text-base">
              <Database class="size-4 shrink-0 text-muted-foreground" />
              {{ t('settingsGeneral.storageCardTitle') }}
            </CardTitle>
          </CardHeader>
          <CardContent class="grid grid-cols-1 gap-4 p-4 pt-0 sm:grid-cols-2 sm:p-6 sm:pt-0 lg:grid-cols-4">
            <div class="rounded-lg border bg-background/50 p-3">
              <div class="text-xs text-muted-foreground">{{ t('settingsGeneral.databaseEngine') }}</div>
              <div class="mt-1 font-mono text-sm uppercase">{{ storageInfo.database_engine }}</div>
            </div>
            <div class="rounded-lg border bg-background/50 p-3">
              <div class="text-xs text-muted-foreground">{{ t('settingsGeneral.secretKeySource') }}</div>
              <div class="mt-1 font-mono text-sm uppercase">{{ storageInfo.secret_key_source }}</div>
            </div>
            <div class="rounded-lg border bg-background/50 p-3">
              <div class="text-xs text-muted-foreground">{{ t('settingsGeneral.outboundProxyEnv') }}</div>
              <div class="mt-1 text-sm">
                {{ storageInfo.outbound_proxy_configured ? t('settingsGeneral.outboundProxyActive') : t('settingsGeneral.outboundProxyDirect') }}
              </div>
            </div>
            <div class="rounded-lg border bg-background/50 p-3">
              <div class="flex items-center gap-1.5 text-xs text-muted-foreground">
                <Shield class="size-3.5 shrink-0" />
                {{ t('settingsGeneral.customCaCerts') }}
              </div>
              <div class="mt-1 break-all text-sm">
                {{ storageInfo.loaded_ca_certs.length > 0 ? storageInfo.loaded_ca_certs.join(', ') : t('settingsGeneral.systemDefaults') }}
              </div>
              <p class="mt-1 text-[11px] text-muted-foreground">
                {{ t('settingsGeneral.caCertsHintPrefix') }} <code class="font-mono">certs/</code> {{ t('settingsGeneral.caCertsHintSuffix') }}
              </p>
            </div>
          </CardContent>
        </Card>

        <!-- Disk Space -->
        <Card>
          <CardHeader class="p-4 sm:p-6">
            <CardTitle class="flex items-center gap-2 text-base">
              <HardDrive class="size-4 shrink-0 text-muted-foreground" />
              {{ t('settingsSystem.diskSpaceTitle') }}
            </CardTitle>
            <CardDescription>{{ t('settingsSystem.diskSpaceDesc') }}</CardDescription>
          </CardHeader>
          <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
            <div v-if="diskSpace.length === 0" class="rounded-md border border-dashed p-5 text-center text-xs text-muted-foreground">
              {{ t('settingsSystem.noDiskFolders') }}
            </div>
            <div v-else class="divide-y rounded-md border text-xs">
              <div v-for="entry in diskSpace" :key="entry.root_folder_id" class="space-y-2 p-3">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="min-w-0 flex-1">
                    <div class="flex flex-wrap items-center gap-2">
                      <span class="font-medium text-foreground">{{ entry.library_name }}</span>
                      <Badge v-if="!entry.exists" variant="destructive" class="text-[10px]">
                        {{ t('settingsSystem.diskMissing') }}
                      </Badge>
                      <Badge
                        v-else-if="!entry.writable"
                        variant="outline"
                        class="border-amber-500/40 bg-amber-500/10 text-[10px] text-amber-800 dark:text-amber-300"
                      >
                        {{ t('settingsSystem.diskReadOnly') }}
                      </Badge>
                      <Badge v-else variant="secondary" class="bg-emerald-500/15 text-[10px] text-emerald-700 dark:text-emerald-400">
                        {{ t('settingsSystem.diskWritable') }}
                      </Badge>
                    </div>
                    <code class="mt-0.5 block break-all font-mono text-[11px] text-muted-foreground">{{ entry.path }}</code>
                  </div>
                  <div class="shrink-0 font-mono tabular-nums text-muted-foreground">
                    <template v-if="entry.free_bytes != null && entry.total_bytes != null">
                      {{ t('settingsSystem.diskFreeOfTotal', { free: formatBytes(entry.free_bytes), total: formatBytes(entry.total_bytes) }) }}
                    </template>
                    <template v-else>—</template>
                  </div>
                </div>
                <div v-if="diskUsedPct(entry) != null" class="h-1.5 w-full overflow-hidden rounded-full bg-muted">
                  <div
                    class="h-full rounded-full transition-all"
                    :class="(diskUsedPct(entry) ?? 0) >= 90 ? 'bg-amber-500' : 'bg-emerald-500'"
                    :style="{ width: `${diskUsedPct(entry)}%` }"
                  />
                </div>
              </div>
            </div>
          </CardContent>
        </Card>
      </div>
    </template>
  </div>
</template>

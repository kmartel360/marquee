<script setup lang="ts">
import {
  ArchiveRestore,
  ArrowLeft,
  ArrowRight,
  Check,
  CircleCheck,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  FolderPlus,
  KeyRound,
  Layers,
  LoaderCircle,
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
import { computed, onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRouter } from 'vue-router'
import DownloadClientFormModal, {
  type DownloadClientKind,
} from '@/components/DownloadClientFormModal.vue'
import IndexerFormModal from '@/components/IndexerFormModal.vue'
import LibraryFormModal, {
  type LibraryModalItem,
  type LibraryModalPreset,
} from '@/components/LibraryFormModal.vue'
import MarqueeLogo from '@/components/MarqueeLogo.vue'
import MediaServerFormModal, {
  type MediaServerType,
} from '@/components/MediaServerFormModal.vue'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'
import { formatDateTime } from '@/lib/format'
import type { QualityProfileOption } from '@/lib/search'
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
  default_tier?: string
  default_quality_profile_id?: string | null
  default_quality_profile_name?: string | null
  default_tags?: string[]
  root_folders: { id: string; path: string; is_default?: boolean }[]
}

interface DownloadClientItem {
  id: string
  name: string
  client_type: string
  protocol: string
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

const { t, locale } = useI18n()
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
const MAX_PASSWORD_BYTES = 256
const username = ref('')
const email = ref('')
const password = ref('')
const confirmPassword = ref('')
const showPassword = ref(false)
const showConfirmPassword = ref(false)
const submittingAdmin = ref(false)

// Metadata (TMDB) state
const tmdbKey = ref('')
const showTmdbKey = ref(false)
const tmdbAlreadyConfigured = ref(false)
const testingTmdb = ref(false)
const savingTmdb = ref(false)

// Libraries state (reuses shared LibraryFormModal from Settings -> Libraries)
const libraries = ref<CreatedLibrary[]>([])
const profiles = ref<QualityProfileOption[]>([])
const libraryModalMode = ref<'create' | null>(null)
const libraryModalPreset = ref<LibraryModalPreset | null>(null)

// Download Client state (Full mode — reuses shared DownloadClientFormModal)
const downloadClients = ref<DownloadClientItem[]>([])
const dlModalOpen = ref(false)
const dlInitialKind = ref<DownloadClientKind>('qbittorrent')

// Indexers state (Full mode — Prowlarr Sync + shared IndexerFormModal)
const indexers = ref<IndexerItem[]>([])
const indexerTab = ref<'prowlarr' | 'manual'>('prowlarr')
const indexerModeTabs = computed<readonly PageTabItem<'prowlarr' | 'manual'>[]>(() => [
  { id: 'prowlarr', label: t('setup.tabProwlarr') },
  { id: 'manual', label: t('setup.tabManual') },
])
const prowlarrUrl = ref('')
const prowlarrApiKey = ref('')
const showProwlarrKey = ref(false)
const prowlarrSyncClients = ref(false)
const testingProwlarr = ref(false)
const syncingProwlarr = ref(false)
const idxModalOpen = ref(false)
const idxInitialPresetId = ref<string>('newznab')

// Media Server state (Full mode — reuses shared MediaServerFormModal)
const mediaServers = ref<MediaServerItem[]>([])
const msModalOpen = ref(false)
const msInitialType = ref<MediaServerType>('plex')

// Finish state
const startBackgroundScan = ref(true)
const finishing = ref(false)

const activeSteps = computed<{ id: WizardStep; label: string; shortLabel: string }[]>(() => {
  if (mode.value === 'full') {
    return [
      { id: 'metadata', label: t('setup.steps.metadata'), shortLabel: t('setup.steps.metadataShort') },
      { id: 'libraries', label: t('setup.steps.libraries'), shortLabel: t('setup.steps.librariesShort') },
      { id: 'downloads', label: t('setup.steps.downloads'), shortLabel: t('setup.steps.downloadsShort') },
      { id: 'indexers', label: t('setup.steps.indexers'), shortLabel: t('setup.steps.indexersShort') },
      { id: 'media_servers', label: t('setup.steps.mediaServers'), shortLabel: t('setup.steps.mediaServersShort') },
      { id: 'finish', label: t('setup.steps.finish'), shortLabel: t('setup.steps.finishShort') },
    ]
  }
  return [
    { id: 'metadata', label: t('setup.steps.metadata'), shortLabel: t('setup.steps.metadataShort') },
    { id: 'libraries', label: t('setup.steps.libraries'), shortLabel: t('setup.steps.librariesShort') },
    { id: 'finish', label: t('setup.steps.finish'), shortLabel: t('setup.steps.finishShort') },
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
    const [onboarding, libs, qualityProfiles, clients, idxs, servers] = await Promise.all([
      apiFetch<OnboardingResponse>('/api/v1/auth/onboarding').catch(() => null),
      apiFetch<CreatedLibrary[]>('/api/v1/libraries').catch(() => []),
      apiFetch<QualityProfileOption[]>('/api/v1/quality/profiles').catch(() => []),
      apiFetch<DownloadClientItem[]>('/api/v1/downloads/clients').catch(() => []),
      apiFetch<IndexerItem[]>('/api/v1/indexers').catch(() => []),
      apiFetch<MediaServerItem[]>('/api/v1/media-servers').catch(() => []),
    ])
    libraries.value = libs
    profiles.value = qualityProfiles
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
    error.value = formatApiError(err, 'setup.restoreUploadFailed')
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
    error.value = formatApiError(err, 'setup.restoreServerFailed')
  } finally {
    restoring.value = false
  }
}

async function continueAfterRestore() {
  if (restoreResult.value?.users_restored) {
    await auth.refreshStatus()
    await router.replace({ name: 'login' })
  } else {
    notice.value = t('setup.restoreCreateAdminNotice')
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
  if (new TextEncoder().encode(password.value).length > MAX_PASSWORD_BYTES) {
    error.value = t('setup.passwordMaxBytesError', { max: MAX_PASSWORD_BYTES })
    return
  }
  if (password.value !== confirmPassword.value) {
    error.value = t('setup.passwordsMismatchError')
    return
  }
  submittingAdmin.value = true
  try {
    await auth.setup(username.value, email.value, password.value, mode.value)
    await loadAuthenticatedWizardState()
    currentStep.value = 'metadata'
  } catch (err) {
    error.value = formatApiError(err, 'setup.createAdminFailed')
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
    notice.value = t('setup.tmdbVerifiedNotice')
  } catch (err) {
    error.value = formatApiError(err, 'setup.tmdbTestFailed')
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
      error.value = formatApiError(err, 'setup.tmdbSaveFailed')
      return
    } finally {
      savingTmdb.value = false
    }
  }
  await goNext()
}

// --- Step: Libraries (shared LibraryFormModal) ---
function openAddLibraryModal(preset?: { value: 'movies' | 'tv' | 'anime'; name: string; tags?: string }) {
  clearMessages()
  libraryModalPreset.value = preset
    ? { media_type: preset.value, name: preset.name, default_tags: preset.tags }
    : null
  libraryModalMode.value = 'create'
}

function closeLibraryModal() {
  libraryModalMode.value = null
  libraryModalPreset.value = null
}

async function onLibraryModalSaved(payload: { message: string; library?: LibraryModalItem }) {
  notice.value = payload.message
  libraries.value = await apiFetch<CreatedLibrary[]>('/api/v1/libraries').catch(() =>
    payload.library ? [...libraries.value, payload.library] : libraries.value,
  )
}

async function removeLibrary(id: string) {
  clearMessages()
  try {
    await apiFetch(`/api/v1/libraries/${id}`, { method: 'DELETE' })
    libraries.value = libraries.value.filter((l) => l.id !== id)
  } catch (err) {
    error.value = formatApiError(err, 'setup.removeLibraryFailed')
  }
}

// --- Step: Download Client (shared DownloadClientFormModal) ---
function openAddDownloadClientModal(kind: DownloadClientKind = 'qbittorrent') {
  clearMessages()
  dlInitialKind.value = kind
  dlModalOpen.value = true
}

async function onDownloadClientSaved(msg: string) {
  notice.value = msg
  downloadClients.value = await apiFetch<DownloadClientItem[]>('/api/v1/downloads/clients').catch(
    () => downloadClients.value,
  )
}

async function removeDownloadClient(id: string) {
  clearMessages()
  try {
    await apiFetch(`/api/v1/downloads/clients/${id}`, { method: 'DELETE' })
    downloadClients.value = downloadClients.value.filter((c) => c.id !== id)
  } catch (err) {
    error.value = formatApiError(err, 'setup.removeClientFailed')
  }
}

// --- Step: Indexers (Prowlarr + shared IndexerFormModal) ---
function openAddIndexerModal(presetId = 'newznab') {
  clearMessages()
  idxInitialPresetId.value = presetId
  idxModalOpen.value = true
}

async function onIndexerSaved(msg: string) {
  notice.value = msg
  indexers.value = await apiFetch<IndexerItem[]>('/api/v1/indexers').catch(() => indexers.value)
}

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
      notice.value = res.message || t('setup.prowlarrConnected', { count: res.indexers_count })
    } else {
      error.value = res.message || t('setup.prowlarrTestFailed')
    }
  } catch (err) {
    error.value = formatApiError(err, 'setup.prowlarrTestFailed')
  } finally {
    testingProwlarr.value = false
  }
}

async function saveAndSyncProwlarr() {
  clearMessages()
  if (!prowlarrUrl.value.trim() || !prowlarrApiKey.value.trim()) return
  syncingProwlarr.value = true
  try {
    await apiFetch('/api/v1/indexers/prowlarr', {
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
    notice.value = t('setup.prowlarrSynced', {
      count: syncRes.indexers_created + syncRes.indexers_updated,
    })
  } catch (err) {
    error.value = formatApiError(err, 'setup.prowlarrSyncFailed')
  } finally {
    syncingProwlarr.value = false
  }
}

async function removeIndexer(id: string) {
  clearMessages()
  try {
    await apiFetch(`/api/v1/indexers/${id}`, { method: 'DELETE' })
    indexers.value = indexers.value.filter((i) => i.id !== id)
  } catch (err) {
    error.value = formatApiError(err, 'setup.removeIndexerFailed')
  }
}

// --- Step: Media Server (shared MediaServerFormModal) ---
function openAddMediaServerModal(type: MediaServerType = 'plex') {
  clearMessages()
  msInitialType.value = type
  msModalOpen.value = true
}

async function onMediaServerSaved(msg: string) {
  notice.value = msg
  mediaServers.value = await apiFetch<MediaServerItem[]>('/api/v1/media-servers').catch(
    () => mediaServers.value,
  )
}

async function removeMediaServer(id: string) {
  clearMessages()
  try {
    await apiFetch(`/api/v1/media-servers/${id}`, { method: 'DELETE' })
    mediaServers.value = mediaServers.value.filter((m) => m.id !== id)
  } catch (err) {
    error.value = formatApiError(err, 'setup.removeMediaServerFailed')
  }
}

// --- Finish & Skip ---
async function completeWizard(triggerScan: boolean) {
  if (isReRun.value && !triggerScan) {
    await router.replace({ name: 'home' })
    return
  }
  finishing.value = true
  clearMessages()
  try {
    await apiFetch('/api/v1/auth/onboarding', {
      method: 'PATCH',
      body: JSON.stringify({ completed: true, current_step: 'finish' }),
    })
    auth.setOnboardingCompleted(true)
    if (triggerScan && libraries.value.length > 0) {
      // Fire-and-forget read-only background scan; live SSE progress renders on the Dashboard.
      void apiFetch('/api/v1/libraries/scan-all?background=true', { method: 'POST' }).catch(() => {})
    }
    await router.replace({ name: 'home' })
  } catch (err) {
    error.value = formatApiError(err, 'setup.completeFailed')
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
            <MarqueeLogo class="size-6 text-foreground" />
          </div>
          <div class="min-w-0">
            <h1 class="text-xl font-semibold tracking-tight">{{ t('setup.title') }}</h1>
            <p v-if="auth.setupRequired" class="text-xs text-muted-foreground">
              {{
                preAuthPhase === 'welcome'
                  ? t('setup.subtitleWelcome')
                  : preAuthPhase === 'restore'
                    ? t('setup.subtitleRestore')
                    : t('setup.subtitleAdmin')
              }}
            </p>
            <p v-else class="text-xs text-muted-foreground">
              {{
                t('setup.stepCounter', {
                  mode: mode === 'full' ? t('setup.modeFull') : t('setup.modeQuick'),
                  current: currentStepIndex + 1,
                  total: activeSteps.length,
                })
              }}
            </p>
          </div>
        </div>

        <div v-if="!auth.setupRequired" class="flex flex-wrap items-center gap-2">
          <Button
            variant="ghost"
            size="sm"
            class="h-10 text-xs sm:h-8"
            @click="toggleMode(mode === 'quick' ? 'full' : 'quick')"
          >
            {{
              t('setup.switchToMode', {
                mode: mode === 'quick' ? t('setup.modeFull') : t('setup.modeQuick'),
              })
            }}
          </Button>
          <Button
            variant="outline"
            size="sm"
            class="h-10 text-xs sm:h-8"
            :disabled="finishing"
            @click="completeWizard(false)"
          >
            {{ isReRun ? t('setup.backToDashboard') : t('setup.skipSetup') }}
          </Button>
        </div>
      </div>

      <!-- Authenticated Stepper Bar -->
      <div
        v-if="!auth.setupRequired"
        class="scrollbar-none flex items-center gap-1.5 overflow-x-auto pb-1"
        :aria-label="t('setup.stepsAria')"
      >
        <button
          v-for="(s, idx) in activeSteps"
          :key="s.id"
          type="button"
          class="flex min-h-10 shrink-0 items-center gap-1.5 rounded-md border px-2.5 py-1.5 text-xs font-medium transition-colors sm:min-h-8"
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
                ? 'bg-emerald-500/20 text-emerald-700 dark:text-emerald-400'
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
        role="alert"
        class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2.5 text-sm text-destructive break-words"
      >
        {{ error }}
      </div>
      <div
        v-if="notice"
        role="status"
        class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2.5 text-sm text-emerald-700 dark:text-emerald-300 break-words"
      >
        <CircleCheck class="size-4 shrink-0" />
        <span>{{ notice }}</span>
      </div>

      <!-- ==================== PRE-AUTH PHASE 0: WELCOME ==================== -->
      <div v-if="auth.setupRequired && preAuthPhase === 'welcome'" class="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <button
          type="button"
          class="group flex flex-col items-start rounded-xl border bg-card p-4 sm:p-6 text-left shadow-xs transition-colors hover:border-primary/60 hover:bg-accent/30"
          @click="preAuthPhase = 'admin'; clearMessages()"
        >
          <div class="mb-4 flex size-11 items-center justify-center rounded-lg border bg-primary/10 text-primary">
            <Sparkles class="size-5" />
          </div>
          <h2 class="text-base font-semibold">{{ t('setup.newInstallTitle') }}</h2>
          <p class="mt-1.5 text-sm text-muted-foreground">
            {{ t('setup.newInstallDesc') }}
          </p>
          <span class="mt-4 inline-flex items-center gap-1.5 text-xs font-medium text-primary">
            {{ t('setup.getStarted') }}
            <ArrowRight class="size-3.5 transition-transform group-hover:translate-x-0.5" />
          </span>
        </button>

        <button
          type="button"
          class="group flex flex-col items-start rounded-xl border bg-card p-4 sm:p-6 text-left shadow-xs transition-colors hover:border-primary/60 hover:bg-accent/30"
          @click="preAuthPhase = 'restore'; clearMessages()"
        >
          <div class="mb-4 flex size-11 items-center justify-center rounded-lg border bg-muted text-foreground">
            <ArchiveRestore class="size-5" />
          </div>
          <h2 class="text-base font-semibold">{{ t('setup.restoreTitle') }}</h2>
          <p class="mt-1.5 text-sm text-muted-foreground">
            {{ t('setup.restoreDesc') }}
          </p>
          <span class="mt-4 inline-flex items-center gap-1.5 text-xs font-medium text-foreground">
            {{ t('setup.restoreAction') }}
            <ArrowRight class="size-3.5 transition-transform group-hover:translate-x-0.5" />
          </span>
        </button>
      </div>

      <!-- ==================== PRE-AUTH: RESTORE FROM BACKUP ==================== -->
      <Card v-else-if="auth.setupRequired && preAuthPhase === 'restore'">
        <CardHeader class="flex flex-col gap-3 space-y-0 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex items-center gap-2">
              <ArchiveRestore class="size-4" />
              {{ t('setup.restoreTitle') }}
            </CardTitle>
            <CardDescription>
              {{ t('setup.restoreCardDescPrefix') }} <code class="font-mono text-xs">marquee-backup-*.json</code>
              {{ t('setup.restoreCardDescMiddle') }} <code class="font-mono text-xs">$CONFIG_DIR/backups/</code>.
            </CardDescription>
          </div>
          <Button
            v-if="!restoreResult"
            variant="ghost"
            size="sm"
            class="h-10 shrink-0 self-start sm:h-8 sm:self-auto"
            @click="preAuthPhase = 'welcome'; clearMessages()"
          >
            <ArrowLeft class="size-3.5" />
            {{ t('common.back') }}
          </Button>
        </CardHeader>
        <CardContent class="space-y-5 p-4 pt-0 sm:p-6 sm:pt-0">
          <!-- Restore Success Summary -->
          <div v-if="restoreResult" class="space-y-4">
            <div class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 p-4 text-sm text-emerald-700 dark:text-emerald-300">
              <div class="flex items-center gap-2 font-medium">
                <CircleCheck class="size-4 shrink-0" />
                {{ t('setup.restoreSuccessTitle', { count: restoreResult.summary.total_records }) }}
              </div>
              <div class="mt-3 grid grid-cols-2 gap-2 text-xs text-foreground/90 sm:grid-cols-3">
                <div>{{ t('setup.restoreCountSettings') }} <strong>{{ restoreResult.summary.restored_settings }}</strong></div>
                <div>{{ t('setup.restoreCountUsers') }} <strong>{{ restoreResult.summary.restored_users }}</strong></div>
                <div>{{ t('setup.restoreCountLibraries') }} <strong>{{ restoreResult.summary.restored_libraries }}</strong></div>
                <div>{{ t('setup.restoreCountClients') }} <strong>{{ restoreResult.summary.restored_download_clients }}</strong></div>
                <div>{{ t('setup.restoreCountIndexers') }} <strong>{{ restoreResult.summary.restored_indexers }}</strong></div>
                <div>{{ t('setup.restoreCountServers') }} <strong>{{ restoreResult.summary.restored_media_servers }}</strong></div>
              </div>
            </div>

            <Button class="h-10 w-full sm:h-9" @click="continueAfterRestore">
              {{
                restoreResult.users_restored
                  ? t('setup.continueToSignIn')
                  : t('setup.createAdminAccount')
              }}
              <ArrowRight class="size-4" />
            </Button>
          </div>

          <!-- Upload & Server Backup Picker -->
          <template v-else>
            <div class="space-y-2">
              <Label for="backup-upload">{{ t('setup.uploadBackupLabel') }}</Label>
              <div class="flex flex-col gap-2 sm:flex-row">
                <input
                  id="backup-upload"
                  type="file"
                  accept=".json,application/json"
                  class="flex h-10 w-full min-w-0 rounded-md border border-input bg-background px-3 py-2 text-base file:mr-3 file:rounded file:border-0 file:bg-muted file:px-2 file:py-0.5 file:text-xs file:font-medium sm:h-9 sm:text-sm"
                  @change="onBackupFileChange"
                />
                <Button
                  class="h-10 shrink-0 sm:h-9"
                  :disabled="!restoreFile || restoring"
                  @click="restoreFromUpload"
                >
                  <Upload class="size-4" />
                  {{ restoring ? t('setup.restoring') : t('setup.restoreFile') }}
                </Button>
              </div>
              <p class="text-xs text-muted-foreground">
                {{ t('setup.restoreSecretHintPrefix') }}
                <code class="font-mono">MARQUEE_SECRET_KEY</code> {{ t('setup.restoreSecretHintOr') }}
                <code class="font-mono">$CONFIG_DIR/secret.key</code>{{ t('setup.restoreSecretHintSuffix') }}
              </p>
            </div>

            <div v-if="serverBackups.length > 0" class="space-y-2 border-t pt-4">
              <Label>{{ t('setup.serverBackupsLabel') }} <code class="font-mono text-xs">$CONFIG_DIR/backups/</code></Label>
              <div class="divide-y rounded-md border">
                <div
                  v-for="b in serverBackups"
                  :key="b.filename"
                  class="flex flex-col gap-2 p-3 sm:flex-row sm:items-center sm:justify-between"
                >
                  <div class="min-w-0 flex-1">
                    <div class="break-all font-mono text-xs font-medium">{{ b.filename }}</div>
                    <div class="text-xs text-muted-foreground">
                      {{ formatBytes(b.size_bytes) }} · {{ formatDateTime(b.created_at, undefined, locale) }}
                    </div>
                  </div>
                  <Button
                    size="sm"
                    variant="outline"
                    class="h-10 shrink-0 sm:h-8"
                    :disabled="restoring"
                    @click="restoreFromServerFile(b.filename)"
                  >
                    {{ t('setup.restoreButton') }}
                  </Button>
                </div>
              </div>
            </div>
          </template>
        </CardContent>
      </Card>

      <!-- ==================== PRE-AUTH: ADMIN ACCOUNT + MODE ==================== -->
      <Card v-else-if="auth.setupRequired && preAuthPhase === 'admin'">
        <CardHeader class="flex flex-col gap-3 space-y-0 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex items-center gap-2">
              <ShieldPlus class="size-4" />
              {{ t('setup.createAdminAccount') }}
            </CardTitle>
            <CardDescription>
              {{ t('setup.adminCardDesc') }}
            </CardDescription>
          </div>
          <Button
            variant="ghost"
            size="sm"
            class="h-10 shrink-0 self-start sm:h-8 sm:self-auto"
            @click="preAuthPhase = 'welcome'; clearMessages()"
          >
            <ArrowLeft class="size-3.5" />
            {{ t('common.back') }}
          </Button>
        </CardHeader>
        <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
          <form class="space-y-4" @submit.prevent="submitAdmin">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label for="setup-username">{{ t('setup.username') }}</Label>
                <Input
                  id="setup-username"
                  v-model="username"
                  autocomplete="username"
                  class="text-base sm:text-sm"
                  placeholder="admin"
                  required
                />
              </div>
              <div class="space-y-1.5">
                <Label for="setup-email">
                  {{ t('setup.email') }} <span class="text-muted-foreground">{{ t('setup.optionalTag') }}</span>
                </Label>
                <Input
                  id="setup-email"
                  v-model="email"
                  type="email"
                  autocomplete="email"
                  class="text-base sm:text-sm"
                  placeholder="admin@example.com"
                />
              </div>
            </div>

            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label for="setup-password">{{ t('setup.password') }}</Label>
                <div class="relative">
                  <Input
                    id="setup-password"
                    v-model="password"
                    :type="showPassword ? 'text' : 'password'"
                    autocomplete="new-password"
                    class="pr-10 text-base sm:text-sm"
                    :placeholder="t('setup.passwordPlaceholder')"
                    minlength="8"
                    required
                  />
                  <button
                    type="button"
                    class="absolute inset-y-0 right-0 flex w-10 items-center justify-center text-muted-foreground hover:text-foreground"
                    :aria-label="showPassword ? t('setup.hidePasswordAria') : t('setup.showPasswordAria')"
                    @click="showPassword = !showPassword"
                  >
                    <EyeOff v-if="showPassword" class="size-4" />
                    <Eye v-else class="size-4" />
                  </button>
                </div>
                <p class="text-[11px] text-muted-foreground">{{ t('setup.passwordBytesHint') }}</p>
              </div>
              <div class="space-y-1.5">
                <Label for="setup-confirm">{{ t('setup.confirmPassword') }}</Label>
                <div class="relative">
                  <Input
                    id="setup-confirm"
                    v-model="confirmPassword"
                    :type="showConfirmPassword ? 'text' : 'password'"
                    autocomplete="new-password"
                    class="pr-10 text-base sm:text-sm"
                    minlength="8"
                    required
                  />
                  <button
                    type="button"
                    class="absolute inset-y-0 right-0 flex w-10 items-center justify-center text-muted-foreground hover:text-foreground"
                    :aria-label="showConfirmPassword ? t('setup.hideConfirmPasswordAria') : t('setup.showConfirmPasswordAria')"
                    @click="showConfirmPassword = !showConfirmPassword"
                  >
                    <EyeOff v-if="showConfirmPassword" class="size-4" />
                    <Eye v-else class="size-4" />
                  </button>
                </div>
              </div>
            </div>

            <!-- Quick vs Full Setup Mode Picker -->
            <div class="space-y-2 border-t pt-4">
              <Label>{{ t('setup.setupExperience') }}</Label>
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
                      {{ t('setup.modeQuick') }}
                      <Badge variant="secondary" class="text-[10px]">{{ t('setup.recommended') }}</Badge>
                    </div>
                    <p class="mt-0.5 text-xs text-muted-foreground">
                      {{ t('setup.quickSetupDesc') }}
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
                    <div class="text-sm font-medium">{{ t('setup.modeFull') }}</div>
                    <p class="mt-0.5 text-xs text-muted-foreground">
                      {{ t('setup.fullSetupDesc') }}
                    </p>
                  </div>
                </button>
              </div>
            </div>

            <Button type="submit" class="h-10 w-full sm:h-9" :disabled="submittingAdmin">
              {{ submittingAdmin ? t('setup.creatingAdmin') : t('setup.createAdminAndContinue') }}
              <ArrowRight class="size-4" />
            </Button>
          </form>
        </CardContent>
      </Card>

      <!-- ==================== AUTHENTICATED WIZARD STEPS ==================== -->
      <Card v-else-if="loadingExisting">
        <CardContent class="flex items-center justify-center gap-2 p-8 text-sm text-muted-foreground">
          <LoaderCircle class="size-4 animate-spin" />
          {{ t('setup.loadingStatus') }}
        </CardContent>
      </Card>

      <template v-else>
        <!-- STEP: METADATA (TMDB) -->
        <Card v-if="currentStep === 'metadata'">
          <CardHeader class="p-4 sm:p-6">
            <CardTitle class="flex flex-wrap items-center gap-2">
              <KeyRound class="size-4" />
              {{ t('setup.metadataTitle') }}
              <Badge
                v-if="tmdbAlreadyConfigured"
                variant="outline"
                class="border-emerald-500/40 bg-emerald-500/10 text-xs text-emerald-700 dark:text-emerald-300"
              >
                {{ t('setup.configuredBadge') }}
              </Badge>
            </CardTitle>
            <CardDescription>
              {{ t('setup.metadataDesc') }}
            </CardDescription>
          </CardHeader>
          <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
            <div class="space-y-1.5">
              <Label for="tmdb-key">{{ t('setup.tmdbKeyLabel') }}</Label>
              <div class="relative">
                <Input
                  id="tmdb-key"
                  v-model="tmdbKey"
                  :type="showTmdbKey ? 'text' : 'password'"
                  autocomplete="off"
                  class="pr-10 text-base sm:text-sm"
                  :placeholder="
                    tmdbAlreadyConfigured
                      ? t('setup.tmdbPlaceholderConfigured')
                      : t('setup.tmdbPlaceholderNew')
                  "
                />
                <button
                  type="button"
                  class="absolute inset-y-0 right-0 flex w-10 items-center justify-center text-muted-foreground hover:text-foreground"
                  :aria-label="showTmdbKey ? t('setup.hideTmdbKeyAria') : t('setup.showTmdbKeyAria')"
                  @click="showTmdbKey = !showTmdbKey"
                >
                  <EyeOff v-if="showTmdbKey" class="size-4" />
                  <Eye v-else class="size-4" />
                </button>
              </div>
              <p class="text-xs text-muted-foreground">
                {{ t('setup.tmdbKeyHint') }}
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
              <Button variant="ghost" class="h-10 sm:h-9" @click="goNext">{{ t('setup.skipForNow') }}</Button>
              <div class="flex flex-wrap gap-2">
                <Button
                  variant="outline"
                  class="h-10 sm:h-9"
                  :disabled="(!tmdbKey.trim() && !tmdbAlreadyConfigured) || testingTmdb"
                  @click="testTmdb"
                >
                  {{ testingTmdb ? t('setup.testing') : t('setup.testKey') }}
                </Button>
                <Button class="h-10 sm:h-9" :disabled="savingTmdb" @click="saveTmdbAndContinue">
                  {{ savingTmdb ? t('common.saving') : t('setup.continue') }}
                  <ArrowRight class="size-4" />
                </Button>
              </div>
            </div>
          </CardContent>
        </Card>

        <!-- STEP: LIBRARIES & ROOT FOLDERS -->
        <Card v-else-if="currentStep === 'libraries'">
          <CardHeader class="flex flex-col gap-3 space-y-0 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6">
            <div class="min-w-0 space-y-1">
              <CardTitle class="flex items-center gap-2">
                <FolderPlus class="size-4" />
                {{ t('setup.librariesTitle') }}
              </CardTitle>
              <CardDescription>
                {{ t('setup.librariesDesc') }}
              </CardDescription>
            </div>
            <Button
              type="button"
              size="sm"
              class="h-10 shrink-0 sm:h-9"
              @click="openAddLibraryModal()"
            >
              <Plus class="size-4" />
              {{ t('setup.addLibrary') }}
            </Button>
          </CardHeader>
          <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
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
                    <Badge v-if="lib.default_quality_profile_name" variant="outline" class="text-[10px]">
                      {{ lib.default_quality_profile_name }}
                    </Badge>
                    <Badge
                      v-for="tag in lib.default_tags ?? []"
                      :key="tag"
                      variant="secondary"
                      class="text-[10px]"
                    >
                      #{{ tag }}
                    </Badge>
                  </div>
                  <div class="mt-0.5 break-all font-mono text-xs text-muted-foreground">
                    {{ lib.root_folders.map((r) => r.path).join(', ') || t('setup.noFolderAttached') }}
                  </div>
                </div>
                <Button
                  size="icon"
                  variant="ghost"
                  class="size-10 shrink-0 sm:size-9"
                  :aria-label="t('setup.removeItemAria', { name: lib.name })"
                  @click="removeLibrary(lib.id)"
                >
                  <Trash2 class="size-4 text-destructive" />
                </Button>
              </div>
            </div>

            <div
              v-else
              class="rounded-lg border border-dashed bg-muted/20 p-5 text-center text-sm text-muted-foreground"
            >
              {{ t('setup.noLibrariesPrefix') }} <strong>{{ t('setup.addLibrary') }}</strong>.
            </div>

            <!-- Quick preset buttons that open the full Add Library modal prefilled -->
            <div class="space-y-1.5">
              <div class="text-xs font-medium text-muted-foreground">{{ t('setup.quickAddPresets') }}</div>
              <div class="flex flex-wrap gap-2">
                <Button
                  v-for="preset in [
                    { value: 'movies' as const, name: 'Movies' },
                    { value: 'movies' as const, name: '4K Movies', tags: '4k' },
                    { value: 'tv' as const, name: 'TV Shows' },
                    { value: 'anime' as const, name: 'Anime' },
                  ]"
                  :key="preset.name"
                  type="button"
                  size="sm"
                  variant="outline"
                  class="h-10 text-xs sm:h-8"
                  @click="openAddLibraryModal(preset)"
                >
                  <Plus class="size-3.5" />
                  {{ preset.name }}
                </Button>
              </div>
            </div>

            <div class="flex flex-wrap items-center justify-between gap-2 pt-2">
              <Button variant="ghost" class="h-10 sm:h-9" @click="goBack">
                <ArrowLeft class="size-4" />
                {{ t('common.back') }}
              </Button>
              <Button class="h-10 sm:h-9" @click="goNext">
                {{ t('setup.continue') }}
                <ArrowRight class="size-4" />
              </Button>
            </div>
          </CardContent>
        </Card>

        <!-- STEP: DOWNLOAD CLIENT (FULL MODE) -->
        <Card v-else-if="currentStep === 'downloads'">
          <CardHeader class="flex flex-col gap-3 space-y-0 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6">
            <div class="min-w-0 space-y-1">
              <CardTitle class="flex items-center gap-2">
                <Download class="size-4" />
                {{ t('setup.downloadsTitle') }}
              </CardTitle>
              <CardDescription>
                {{ t('setup.downloadsDesc') }}
              </CardDescription>
            </div>
            <Button
              type="button"
              size="sm"
              class="h-10 shrink-0 sm:h-9"
              @click="openAddDownloadClientModal()"
            >
              <Plus class="size-4" />
              {{ t('setup.addDownloadClient') }}
            </Button>
          </CardHeader>
          <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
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
                  class="size-10 shrink-0 sm:size-9"
                  :aria-label="t('setup.removeItemAria', { name: c.name })"
                  @click="removeDownloadClient(c.id)"
                >
                  <Trash2 class="size-4 text-destructive" />
                </Button>
              </div>
            </div>

            <div
              v-else
              class="rounded-lg border border-dashed bg-muted/20 p-5 text-center text-sm text-muted-foreground"
            >
              {{ t('setup.noDownloadsPrefix') }}
              <strong>{{ t('setup.addDownloadClient') }}</strong>.
            </div>

            <div class="space-y-1.5">
              <div class="text-xs font-medium text-muted-foreground">{{ t('setup.quickAddClient') }}</div>
              <div class="flex flex-wrap gap-2">
                <Button
                  v-for="preset in [
                    { kind: 'qbittorrent' as const, label: 'qBittorrent' },
                    { kind: 'sabnzbd' as const, label: 'SABnzbd' },
                    { kind: 'nzbget' as const, label: 'NZBGet' },
                    { kind: 'transmission' as const, label: 'Transmission' },
                    { kind: 'deluge' as const, label: 'Deluge' },
                  ]"
                  :key="preset.kind"
                  type="button"
                  size="sm"
                  variant="outline"
                  class="h-10 text-xs sm:h-8"
                  @click="openAddDownloadClientModal(preset.kind)"
                >
                  <Plus class="size-3.5" />
                  {{ preset.label }}
                </Button>
              </div>
            </div>

            <div class="flex flex-wrap items-center justify-between gap-2 border-t pt-4">
              <Button variant="ghost" class="h-10 sm:h-9" @click="goBack">
                <ArrowLeft class="size-4" />
                {{ t('common.back') }}
              </Button>
              <Button class="h-10 sm:h-9" @click="goNext">
                {{ downloadClients.length > 0 ? t('setup.continue') : t('setup.skipForNow') }}
                <ArrowRight class="size-4" />
              </Button>
            </div>
          </CardContent>
        </Card>

        <!-- STEP: INDEXERS (FULL MODE) -->
        <Card v-else-if="currentStep === 'indexers'">
          <CardHeader class="flex flex-col gap-3 space-y-0 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6">
            <div class="min-w-0 space-y-1">
              <CardTitle class="flex items-center gap-2">
                <Radio class="size-4" />
                {{ t('setup.indexersTitle') }}
              </CardTitle>
              <CardDescription>
                {{ t('setup.indexersDesc') }}
              </CardDescription>
            </div>
            <Button
              type="button"
              size="sm"
              variant="outline"
              class="h-10 shrink-0 sm:h-9"
              @click="openAddIndexerModal()"
            >
              <Plus class="size-4" />
              {{ t('setup.addIndexer') }}
            </Button>
          </CardHeader>
          <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
            <div v-if="indexers.length > 0" class="divide-y rounded-md border text-sm">
              <div
                v-for="idx in indexers"
                :key="idx.id"
                class="flex items-center justify-between gap-2 px-3 py-2.5"
              >
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-center gap-1.5 font-medium">
                    {{ idx.name }}
                    <Badge variant="secondary" class="text-[10px] uppercase">{{ idx.protocol }}</Badge>
                  </div>
                  <div class="break-all font-mono text-xs text-muted-foreground">{{ idx.base_url }}</div>
                </div>
                <Button
                  size="icon"
                  variant="ghost"
                  class="size-10 shrink-0 sm:size-9"
                  :aria-label="t('setup.removeItemAria', { name: idx.name })"
                  @click="removeIndexer(idx.id)"
                >
                  <Trash2 class="size-4 text-destructive" />
                </Button>
              </div>
            </div>

            <!-- Mode Tabs -->
            <PageTabs
              v-model="indexerTab"
              :tabs="indexerModeTabs"
              :aria-label="t('setup.indexerModeAria')"
              @update:model-value="clearMessages"
            />

            <!-- Prowlarr Tab -->
            <div v-if="indexerTab === 'prowlarr'" class="space-y-3">
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div class="space-y-1">
                  <Label for="prowlarr-url">{{ t('setup.prowlarrUrlLabel') }}</Label>
                  <Input
                    id="prowlarr-url"
                    v-model="prowlarrUrl"
                    class="font-mono text-base sm:text-sm"
                    placeholder="http://prowlarr:9696"
                  />
                </div>
                <div class="space-y-1">
                  <Label for="prowlarr-key">{{ t('setup.prowlarrKeyLabel') }}</Label>
                  <div class="relative">
                    <Input
                      id="prowlarr-key"
                      v-model="prowlarrApiKey"
                      :type="showProwlarrKey ? 'text' : 'password'"
                      autocomplete="off"
                      class="pr-10 text-base sm:text-sm"
                      :placeholder="t('setup.prowlarrKeyPlaceholder')"
                    />
                    <button
                      type="button"
                      class="absolute inset-y-0 right-0 flex w-10 items-center justify-center text-muted-foreground hover:text-foreground"
                      :aria-label="showProwlarrKey ? t('setup.hideProwlarrKeyAria') : t('setup.showProwlarrKeyAria')"
                      @click="showProwlarrKey = !showProwlarrKey"
                    >
                      <EyeOff v-if="showProwlarrKey" class="size-4" />
                      <Eye v-else class="size-4" />
                    </button>
                  </div>
                </div>
              </div>

              <label class="flex min-h-10 cursor-pointer items-center gap-2.5 py-2 text-sm">
                <input
                  v-model="prowlarrSyncClients"
                  type="checkbox"
                  class="size-4 rounded border-input accent-primary"
                />
                <span>{{ t('setup.prowlarrSyncClients') }}</span>
              </label>

              <div class="flex flex-wrap gap-2">
                <Button
                  variant="outline"
                  class="h-10 sm:h-9"
                  :disabled="!prowlarrUrl.trim() || !prowlarrApiKey.trim() || testingProwlarr"
                  @click="testProwlarr"
                >
                  {{ testingProwlarr ? t('setup.testing') : t('setup.testProwlarr') }}
                </Button>
                <Button
                  variant="secondary"
                  class="h-10 sm:h-9"
                  :disabled="!prowlarrUrl.trim() || !prowlarrApiKey.trim() || syncingProwlarr"
                  @click="saveAndSyncProwlarr"
                >
                  {{ syncingProwlarr ? t('setup.syncing') : t('setup.saveAndSyncIndexers') }}
                </Button>
              </div>
            </div>

            <!-- Manual Tab (uses shared IndexerFormModal) -->
            <div v-else class="space-y-3">
              <p class="text-xs text-muted-foreground">
                {{ t('setup.manualIndexerHint') }}
              </p>
              <div class="flex flex-wrap gap-2">
                <Button
                  v-for="preset in [
                    { id: 'newznab', label: 'Newznab (Custom)' },
                    { id: 'nzbgeek', label: 'NZBgeek' },
                    { id: 'torznab', label: 'Torznab' },
                    { id: 'torrent_rss', label: 'Torrent RSS Feed' },
                  ]"
                  :key="preset.id"
                  type="button"
                  size="sm"
                  variant="outline"
                  class="h-10 text-xs sm:h-8"
                  @click="openAddIndexerModal(preset.id)"
                >
                  <Plus class="size-3.5" />
                  {{ preset.label }}
                </Button>
              </div>
            </div>

            <div class="flex flex-wrap items-center justify-between gap-2 border-t pt-4">
              <Button variant="ghost" class="h-10 sm:h-9" @click="goBack">
                <ArrowLeft class="size-4" />
                {{ t('common.back') }}
              </Button>
              <Button class="h-10 sm:h-9" @click="goNext">
                {{ indexers.length > 0 ? t('setup.continue') : t('setup.skipForNow') }}
                <ArrowRight class="size-4" />
              </Button>
            </div>
          </CardContent>
        </Card>

        <!-- STEP: MEDIA SERVER (FULL MODE) -->
        <Card v-else-if="currentStep === 'media_servers'">
          <CardHeader class="flex flex-col gap-3 space-y-0 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6">
            <div class="min-w-0 space-y-1">
              <CardTitle class="flex items-center gap-2">
                <Server class="size-4" />
                {{ t('setup.mediaServersTitle') }}
              </CardTitle>
              <CardDescription>
                {{ t('setup.mediaServersDesc') }}
              </CardDescription>
            </div>
            <Button
              type="button"
              size="sm"
              class="h-10 shrink-0 sm:h-9"
              @click="openAddMediaServerModal()"
            >
              <Plus class="size-4" />
              {{ t('setup.addMediaServer') }}
            </Button>
          </CardHeader>
          <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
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
                  class="size-10 shrink-0 sm:size-9"
                  :aria-label="t('setup.removeItemAria', { name: srv.name })"
                  @click="removeMediaServer(srv.id)"
                >
                  <Trash2 class="size-4 text-destructive" />
                </Button>
              </div>
            </div>

            <div
              v-else
              class="rounded-lg border border-dashed bg-muted/20 p-5 text-center text-sm text-muted-foreground"
            >
              {{ t('setup.noMediaServersPrefix') }}
              <strong>{{ t('setup.addMediaServer') }}</strong>.
            </div>

            <div class="space-y-1.5">
              <div class="text-xs font-medium text-muted-foreground">{{ t('setup.quickConnect') }}</div>
              <div class="flex flex-wrap gap-2">
                <Button
                  v-for="preset in [
                    { type: 'plex' as const, label: t('setup.plexOauthPreset') },
                    { type: 'jellyfin' as const, label: 'Jellyfin' },
                    { type: 'emby' as const, label: 'Emby' },
                  ]"
                  :key="preset.type"
                  type="button"
                  size="sm"
                  variant="outline"
                  class="h-10 text-xs sm:h-8"
                  @click="openAddMediaServerModal(preset.type)"
                >
                  <Plus class="size-3.5" />
                  {{ preset.label }}
                </Button>
              </div>
            </div>

            <div class="flex flex-wrap items-center justify-between gap-2 border-t pt-4">
              <Button variant="ghost" class="h-10 sm:h-9" @click="goBack">
                <ArrowLeft class="size-4" />
                {{ t('common.back') }}
              </Button>
              <Button class="h-10 sm:h-9" @click="goNext">
                {{ mediaServers.length > 0 ? t('setup.continue') : t('setup.skipForNow') }}
                <ArrowRight class="size-4" />
              </Button>
            </div>
          </CardContent>
        </Card>

        <!-- STEP: SUMMARY & LAUNCH -->
        <Card v-else>
          <CardHeader class="p-4 sm:p-6">
            <CardTitle class="flex items-center gap-2">
              <Rocket class="size-4" />
              {{ t('setup.readyTitle') }}
            </CardTitle>
            <CardDescription>
              {{ t('setup.readyDesc') }}
            </CardDescription>
          </CardHeader>
          <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <div class="flex items-center justify-between gap-2 rounded-md border px-3 py-2 text-sm">
                <span>{{ t('setup.summaryTmdb') }}</span>
                <Badge :variant="tmdbAlreadyConfigured ? 'default' : 'outline'">
                  {{ tmdbAlreadyConfigured ? t('setup.configuredBadge') : t('setup.skippedBadge') }}
                </Badge>
              </div>
              <div class="flex items-center justify-between gap-2 rounded-md border px-3 py-2 text-sm">
                <span>{{ t('setup.steps.libraries') }}</span>
                <Badge :variant="libraries.length > 0 ? 'default' : 'outline'">
                  {{ t('setup.summaryConfiguredCount', { count: libraries.length }) }}
                </Badge>
              </div>
              <div class="flex items-center justify-between gap-2 rounded-md border px-3 py-2 text-sm">
                <span>{{ t('setup.downloadsTitle') }}</span>
                <Badge :variant="downloadClients.length > 0 ? 'default' : 'outline'">
                  {{ t('setup.summaryConfiguredCount', { count: downloadClients.length }) }}
                </Badge>
              </div>
              <div class="flex items-center justify-between gap-2 rounded-md border px-3 py-2 text-sm">
                <span>{{ t('setup.indexersTitle') }}</span>
                <Badge :variant="indexers.length > 0 ? 'default' : 'outline'">
                  {{ t('setup.summaryConfiguredCount', { count: indexers.length }) }}
                </Badge>
              </div>
              <div class="flex items-center justify-between gap-2 rounded-md border px-3 py-2 text-sm sm:col-span-2">
                <span>{{ t('setup.mediaServersTitle') }}</span>
                <Badge :variant="mediaServers.length > 0 ? 'default' : 'outline'">
                  {{ t('setup.summaryConfiguredCount', { count: mediaServers.length }) }}
                </Badge>
              </div>
            </div>

            <label
              v-if="libraries.length > 0"
              class="flex min-h-10 cursor-pointer items-center gap-2.5 rounded-md border bg-muted/30 px-3 py-2.5 text-sm"
            >
              <input
                v-model="startBackgroundScan"
                type="checkbox"
                class="size-4 rounded border-input accent-primary"
              />
              <span>
                {{ t('setup.startBackgroundScan') }}
              </span>
            </label>

            <div class="flex flex-wrap items-center justify-between gap-2 pt-2">
              <Button variant="ghost" class="h-10 sm:h-9" @click="goBack">
                <ArrowLeft class="size-4" />
                {{ t('common.back') }}
              </Button>
              <Button
                class="h-10 sm:h-9"
                :disabled="finishing"
                @click="completeWizard(startBackgroundScan)"
              >
                <Rocket class="size-4" />
                {{ finishing ? t('setup.launching') : t('setup.enterMarquee') }}
              </Button>
            </div>
          </CardContent>
        </Card>
      </template>
    </div>

    <LibraryFormModal
      :mode="libraryModalMode"
      :profiles="profiles"
      :preset="libraryModalPreset"
      @close="closeLibraryModal"
      @saved="onLibraryModalSaved"
    />

    <DownloadClientFormModal
      :open="dlModalOpen"
      :initial-kind="dlInitialKind"
      @close="dlModalOpen = false"
      @saved="onDownloadClientSaved"
    />

    <IndexerFormModal
      :open="idxModalOpen"
      :download-clients="downloadClients"
      :initial-preset-id="idxInitialPresetId"
      @close="idxModalOpen = false"
      @saved="onIndexerSaved"
    />

    <MediaServerFormModal
      :open="msModalOpen"
      :initial-type="msInitialType"
      @close="msModalOpen = false"
      @saved="onMediaServerSaved"
    />
  </div>
</template>

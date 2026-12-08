<script setup lang="ts">
import {
  Check,
  ChevronDown,
  CircleCheck,
  Copy,
  Eye,
  EyeOff,
  Info,
  KeyRound,
  Lock,
  Play,
  Plus,
  RefreshCw,
  ShieldAlert,
  Tv,
  Undo2,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch, getBasePath } from '@/lib/api'
import { copyToClipboard } from '@/lib/clipboard'
import { useAuthStore } from '@/stores/auth'

const { t } = useI18n()
const authStore = useAuthStore()

type AuthTabId = 'local' | 'oidc' | 'plex' | 'jellyfin' | 'forward_auth'

interface AuthSettingsPayload {
  local_login_enabled: boolean
  trusted_proxies_configured: boolean
  oidc: {
    enabled: boolean
    issuer_url: string
    client_id: string
    scopes: string
    button_label: string
    group_claim: string
    group_role_map: Record<string, string>
    default_role: string
    auto_provision: boolean
    allow_insecure_tls: boolean
    has_client_secret: boolean
  }
  plex: {
    enabled: boolean
    client_identifier: string
    server_machine_id: string | null
    allow_shared_users: boolean
    default_role: string
    auto_provision: boolean
    api_base_url: string
  }
  jellyfin: {
    enabled: boolean
    server_type: 'jellyfin' | 'emby'
    server_url: string
    default_role: string
    auto_provision: boolean
    allow_insecure_tls: boolean
  }
  forward_auth: {
    enabled: boolean
    preset: 'authelia' | 'authentik' | 'pangolin' | 'tailscale' | 'cloudflare' | 'custom'
    user_header: string
    email_header: string
    groups_header: string
    group_delimiter: string
    group_role_map: Record<string, string>
    default_role: string
    auto_provision: boolean
    cf_team_domain: string
    cf_audience_tag: string
    cf_verify_jwt: boolean
  }
}

const activeTab = ref<AuthTabId>('local')
const loading = ref(true)
const settings = ref<AuthSettingsPayload | null>(null)
const savedSnapshot = ref<{
  local_login_enabled: boolean
  oidc: string
  plex: string
  jellyfin: string
  forward_auth: string
} | null>(null)
const savedEnabled = ref({
  oidc: false,
  plex: false,
  jellyfin: false,
  forward_auth: false,
})

const pendingLocalDisable = ref(false)
const savingLocal = ref(false)
const savingOidc = ref(false)
const testingOidc = ref(false)
const savingPlex = ref(false)
const savingJellyfin = ref(false)
const testingJellyfin = ref(false)
const savingForwardAuth = ref(false)

const oidcSecretInput = ref('')
const showOidcSecret = ref(false)
const clearOidcSecret = ref(false)
const copiedCallback = ref(false)

const availableRoles = ref<string[]>(['Admin', 'Moderator', 'User', 'Viewer'])
const showOidcAdvanced = ref(false)
const showJellyfinAdvanced = ref(false)
const newOidcGroup = ref('')
const newOidcRole = ref('User')
const newFaGroup = ref('')
const newFaRole = ref('User')
const statusMessage = ref<string | null>(null)
const error = ref<string | null>(null)
const discoveryResult = ref<string | null>(null)
const jellyfinResult = ref<string | null>(null)

const oidcCallbackUrl = computed(() => {
  const origin = typeof window !== 'undefined' ? window.location.origin : ''
  return `${origin}${getBasePath()}/api/v1/auth/oidc/callback`
})

const tabs = computed<PageTabItem<AuthTabId>[]>(() => [
  {
    id: 'local',
    label: t('settingsAuth.tabLocal'),
    icon: Lock,
    count: settings.value?.local_login_enabled ? t('settingsAuth.tabOn') : undefined,
  },
  {
    id: 'oidc',
    label: t('settingsAuth.tabOidc'),
    icon: KeyRound,
    count: savedEnabled.value.oidc ? t('settingsAuth.tabOn') : undefined,
  },
  {
    id: 'plex',
    label: t('settingsAuth.tabPlex'),
    icon: Play,
    count: savedEnabled.value.plex ? t('settingsAuth.tabOn') : undefined,
  },
  {
    id: 'jellyfin',
    label: t('settingsAuth.tabJellyfin'),
    icon: Tv,
    count: savedEnabled.value.jellyfin ? t('settingsAuth.tabOn') : undefined,
  },
  {
    id: 'forward_auth',
    label: t('settingsAuth.tabForwardAuth'),
    icon: ShieldAlert,
    count: savedEnabled.value.forward_auth ? t('settingsAuth.tabOn') : undefined,
  },
])

const anyExternalProviderSaved = computed(
  () =>
    savedEnabled.value.oidc ||
    savedEnabled.value.plex ||
    savedEnabled.value.jellyfin ||
    savedEnabled.value.forward_auth,
)

const oidcDirty = computed(() => {
  if (!settings.value || !savedSnapshot.value) return false
  return (
    JSON.stringify(settings.value.oidc) !== savedSnapshot.value.oidc ||
    oidcSecretInput.value.trim().length > 0 ||
    clearOidcSecret.value
  )
})

const plexDirty = computed(() => {
  if (!settings.value || !savedSnapshot.value) return false
  return JSON.stringify(settings.value.plex) !== savedSnapshot.value.plex
})

const jellyfinDirty = computed(() => {
  if (!settings.value || !savedSnapshot.value) return false
  return JSON.stringify(settings.value.jellyfin) !== savedSnapshot.value.jellyfin
})

const forwardAuthDirty = computed(() => {
  if (!settings.value || !savedSnapshot.value) return false
  return JSON.stringify(settings.value.forward_auth) !== savedSnapshot.value.forward_auth
})

const plexMissingMachineId = computed(
  () => Boolean(settings.value?.plex.enabled) && !(settings.value?.plex.server_machine_id ?? '').trim(),
)

function addGroupRoleMapping(provider: 'oidc' | 'forward_auth') {
  if (!settings.value) return
  const groupInput = provider === 'oidc' ? newOidcGroup : newFaGroup
  const roleInput = provider === 'oidc' ? newOidcRole : newFaRole
  const group = groupInput.value.trim()
  if (!group) return
  const map = settings.value[provider].group_role_map ?? {}
  settings.value[provider].group_role_map = { ...map, [group]: roleInput.value || 'User' }
  groupInput.value = ''
}

function updateGroupRoleMapping(provider: 'oidc' | 'forward_auth', group: string, role: string) {
  if (!settings.value) return
  settings.value[provider].group_role_map = {
    ...(settings.value[provider].group_role_map ?? {}),
    [group]: role,
  }
}

function removeGroupRoleMapping(provider: 'oidc' | 'forward_auth', group: string) {
  if (!settings.value) return
  const next = { ...(settings.value[provider].group_role_map ?? {}) }
  delete next[group]
  settings.value[provider].group_role_map = next
}

async function copyOidcCallback() {
  const ok = await copyToClipboard(oidcCallbackUrl.value)
  if (ok) {
    copiedCallback.value = true
    setTimeout(() => {
      copiedCallback.value = false
    }, 2000)
  } else {
    error.value = t('settingsAuth.copyCallbackFailed')
  }
}

async function load() {
  loading.value = true
  error.value = null
  try {
    const [data, rolesRes] = await Promise.all([
      apiFetch<AuthSettingsPayload>('/api/v1/settings/auth'),
      apiFetch<{ roles: { name: string }[] }>('/api/v1/iam/roles').catch(() => null),
    ])
    settings.value = data
    if (rolesRes?.roles?.length) {
      availableRoles.value = rolesRes.roles.map((r) => r.name)
    }
    savedEnabled.value = {
      oidc: data.oidc.enabled,
      plex: data.plex.enabled,
      jellyfin: data.jellyfin.enabled,
      forward_auth: data.forward_auth.enabled,
    }
    savedSnapshot.value = {
      local_login_enabled: data.local_login_enabled,
      oidc: JSON.stringify(data.oidc),
      plex: JSON.stringify(data.plex),
      jellyfin: JSON.stringify(data.jellyfin),
      forward_auth: JSON.stringify(data.forward_auth),
    }
    pendingLocalDisable.value = false
  } catch (err) {
    error.value = formatApiError(err, t('settingsAuth.loadFailed'))
  } finally {
    loading.value = false
  }
}

onMounted(load)

function flash(msg: string) {
  statusMessage.value = msg
  error.value = null
  setTimeout(() => {
    if (statusMessage.value === msg) statusMessage.value = null
  }, 4000)
}

function onLocalCheckboxChange(next: boolean) {
  if (!settings.value) return
  if (!next) {
    // Require explicit confirmation before disabling local password login.
    pendingLocalDisable.value = true
    return
  }
  pendingLocalDisable.value = false
  void toggleLocal(true)
}

async function toggleLocal(next: boolean) {
  if (!settings.value) return
  savingLocal.value = true
  error.value = null
  settings.value.local_login_enabled = next
  try {
    await apiFetch('/api/v1/settings/auth/local', {
      method: 'PUT',
      body: JSON.stringify({ enabled: next }),
    })
    pendingLocalDisable.value = false
    if (savedSnapshot.value) {
      savedSnapshot.value.local_login_enabled = next
    }
    flash(next ? t('settingsAuth.localEnabledNotice') : t('settingsAuth.localDisabledNotice'))
    void authStore.refreshStatus().catch(() => null)
  } catch (err) {
    error.value = formatApiError(err, t('settingsAuth.localUpdateFailed'))
    await load()
  } finally {
    savingLocal.value = false
  }
}

async function saveOidc() {
  if (!settings.value) return
  savingOidc.value = true
  error.value = null
  try {
    const trimmedSecret = oidcSecretInput.value.trim()
    await apiFetch('/api/v1/settings/auth/oidc', {
      method: 'PUT',
      body: JSON.stringify({
        ...settings.value.oidc,
        client_secret: clearOidcSecret.value ? '' : trimmedSecret || null,
      }),
    })
    oidcSecretInput.value = ''
    clearOidcSecret.value = false
    showOidcSecret.value = false
    flash(t('settingsAuth.oidcSavedNotice'))
    await load()
    void authStore.refreshStatus().catch(() => null)
  } catch (err) {
    error.value = formatApiError(err, t('settingsAuth.oidcSaveFailed'))
  } finally {
    savingOidc.value = false
  }
}

async function testOidcDiscovery() {
  if (!settings.value) return
  testingOidc.value = true
  discoveryResult.value = null
  error.value = null
  try {
    const doc = await apiFetch<{ issuer: string; authorization_endpoint: string }>(
      '/api/v1/auth/oidc/test',
      {
        method: 'POST',
        body: JSON.stringify({
          issuer_url: settings.value.oidc.issuer_url,
          allow_insecure_tls: settings.value.oidc.allow_insecure_tls,
        }),
      },
    )
    discoveryResult.value = t('settingsAuth.oidcDiscoveryConnected', {
      issuer: doc.issuer,
      endpoint: doc.authorization_endpoint,
    })
  } catch (err) {
    error.value = formatApiError(err, t('settingsAuth.oidcDiscoveryFailed'))
  } finally {
    testingOidc.value = false
  }
}

async function savePlex() {
  if (!settings.value) return
  savingPlex.value = true
  error.value = null
  try {
    await apiFetch('/api/v1/settings/auth/plex', {
      method: 'PUT',
      body: JSON.stringify(settings.value.plex),
    })
    flash(t('settingsAuth.plexSavedNotice'))
    await load()
    void authStore.refreshStatus().catch(() => null)
  } catch (err) {
    error.value = formatApiError(err, t('settingsAuth.plexSaveFailed'))
  } finally {
    savingPlex.value = false
  }
}

async function saveJellyfin() {
  if (!settings.value) return
  savingJellyfin.value = true
  error.value = null
  try {
    await apiFetch('/api/v1/settings/auth/jellyfin', {
      method: 'PUT',
      body: JSON.stringify(settings.value.jellyfin),
    })
    flash(t('settingsAuth.jellyfinSavedNotice'))
    await load()
    void authStore.refreshStatus().catch(() => null)
  } catch (err) {
    error.value = formatApiError(err, t('settingsAuth.jellyfinSaveFailed'))
  } finally {
    savingJellyfin.value = false
  }
}

async function testJellyfin() {
  if (!settings.value) return
  testingJellyfin.value = true
  jellyfinResult.value = null
  error.value = null
  try {
    const info = await apiFetch<{ ServerName?: string; Version?: string }>(
      '/api/v1/auth/jellyfin/test',
      {
        method: 'POST',
        body: JSON.stringify({
          server_url: settings.value.jellyfin.server_url,
          allow_insecure_tls: settings.value.jellyfin.allow_insecure_tls,
        }),
      },
    )
    jellyfinResult.value = t('settingsAuth.jellyfinConnected', {
      name: info.ServerName ?? t('settingsAuth.jellyfinDefaultServer'),
      version: info.Version ?? '?',
    })
  } catch (err) {
    error.value = formatApiError(err, t('settingsAuth.jellyfinTestFailed'))
  } finally {
    testingJellyfin.value = false
  }
}

async function saveForwardAuth() {
  if (!settings.value) return
  savingForwardAuth.value = true
  error.value = null
  try {
    await apiFetch('/api/v1/settings/auth/forward-auth', {
      method: 'PUT',
      body: JSON.stringify(settings.value.forward_auth),
    })
    flash(t('settingsAuth.forwardAuthSavedNotice'))
    await load()
    void authStore.refreshStatus().catch(() => null)
  } catch (err) {
    error.value = formatApiError(err, t('settingsAuth.forwardAuthSaveFailed'))
  } finally {
    savingForwardAuth.value = false
  }
}
</script>

<template>
  <div class="space-y-4">
    <!-- Loading / initial error states -->
    <div
      v-if="loading && !settings"
      class="flex items-center gap-2 rounded-lg border bg-card p-6 text-sm text-muted-foreground"
    >
      <RefreshCw class="size-4 animate-spin" />
      {{ t('settingsAuth.loading') }}
    </div>

    <div
      v-else-if="!settings && error"
      class="flex flex-col gap-3 rounded-lg border border-destructive/40 bg-destructive/10 p-4 text-sm text-destructive sm:flex-row sm:items-center sm:justify-between"
    >
      <span>{{ error }}</span>
      <Button size="sm" variant="outline" class="h-10 sm:h-8 shrink-0" @click="load">
        <RefreshCw class="size-3.5" />
        {{ t('settingsAuth.retry') }}
      </Button>
    </div>

    <template v-if="settings">
      <PageTabs v-model="activeTab" :tabs="tabs" :aria-label="t('settingsAuth.tabsAria')" />

      <div
        v-if="statusMessage"
        class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-700 dark:text-emerald-300"
      >
        <CircleCheck class="size-4 shrink-0" />
        {{ statusMessage }}
      </div>
      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
      >
        {{ error }}
      </div>

      <!-- TAB 1: Local & General -->
      <div v-if="activeTab === 'local'" class="space-y-4">
        <Card>
          <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
            <div class="min-w-0 space-y-1">
              <CardTitle class="flex flex-wrap items-center gap-2 text-base">
                <Lock class="size-4 shrink-0 text-muted-foreground" />
                {{ t('settingsAuth.localTitle') }}
                <Badge
                  :variant="settings.local_login_enabled ? 'secondary' : 'outline'"
                  class="text-[10px]"
                  :class="
                    settings.local_login_enabled
                      ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400'
                      : 'text-muted-foreground'
                  "
                >
                  {{ settings.local_login_enabled ? t('settingsAuth.enabledBadge') : t('settingsAuth.disabledBadge') }}
                </Badge>
              </CardTitle>
              <CardDescription>
                {{ t('settingsAuth.localDesc') }}
              </CardDescription>
            </div>

            <label class="inline-flex min-h-10 shrink-0 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
              <input
                :checked="settings.local_login_enabled && !pendingLocalDisable"
                type="checkbox"
                :aria-label="t('settingsAuth.enableLocalAria')"
                class="size-4 cursor-pointer rounded accent-primary"
                :disabled="savingLocal"
                @change="onLocalCheckboxChange(($event.target as HTMLInputElement).checked)"
              />
              <span class="text-xs text-muted-foreground sm:hidden">{{ t('settingsAuth.enabledBadge') }}</span>
            </label>
          </CardHeader>

          <CardContent
            v-if="pendingLocalDisable"
            class="flex flex-col gap-3 border-t p-4 text-xs sm:flex-row sm:items-center sm:justify-between sm:p-6"
          >
            <div class="space-y-1 text-muted-foreground">
              <p class="font-medium text-foreground">{{ t('settingsAuth.confirmDisableLocalTitle') }}</p>
              <p v-if="!anyExternalProviderSaved" class="text-amber-800 dark:text-amber-300">
                {{ t('settingsAuth.confirmDisableLocalBlocked') }}
              </p>
              <p v-else>
                {{ t('settingsAuth.confirmDisableLocalHintPrefix') }}
                <code class="rounded bg-muted px-1 py-0.5 font-mono text-foreground">marquee reset-auth</code>{{ t('settingsAuth.confirmDisableLocalHintSuffix') }}
              </p>
            </div>
            <div class="flex flex-wrap gap-2 shrink-0">
              <Button
                size="sm"
                variant="ghost"
                class="h-10 sm:h-8"
                :disabled="savingLocal"
                @click="pendingLocalDisable = false"
              >
                {{ t('common.cancel') }}
              </Button>
              <Button
                size="sm"
                variant="destructive"
                class="h-10 sm:h-8"
                :disabled="savingLocal || !anyExternalProviderSaved"
                @click="toggleLocal(false)"
              >
                {{ savingLocal ? t('settingsAuth.disabling') : t('settingsAuth.disableLocalLogin') }}
              </Button>
            </div>
          </CardContent>
        </Card>

        <!-- Account Linking Security Policy Banner -->
        <div class="flex items-start gap-2.5 rounded-lg border bg-card/60 p-4 text-xs text-muted-foreground">
          <Info class="mt-0.5 size-4 shrink-0 text-foreground/70" />
          <div class="space-y-1">
            <p>
              <strong class="font-medium text-foreground">{{ t('settingsAuth.accountLinkingTitle') }}</strong>
              {{ t('settingsAuth.accountLinkingPart1') }}
              <code class="rounded bg-muted px-1 py-0.5">email_verified</code>{{ t('settingsAuth.accountLinkingPart2') }}
            </p>
            <p>
              {{ t('settingsAuth.accountLinkingPart3Prefix') }}
              <strong class="font-medium text-foreground">{{ t('settingsAuth.accountLinkingPart3Strong') }}</strong>{{ t('settingsAuth.accountLinkingPart3Suffix') }}
            </p>
          </div>
        </div>

        <!-- External Providers Overview -->
        <Card>
          <CardHeader class="p-4 sm:p-6">
            <CardTitle class="text-base">{{ t('settingsAuth.externalOverviewTitle') }}</CardTitle>
            <CardDescription>
              {{ t('settingsAuth.externalOverviewDesc') }}
            </CardDescription>
          </CardHeader>
          <CardContent class="grid grid-cols-1 gap-3 p-4 pt-0 sm:grid-cols-2 sm:p-6 sm:pt-0">
            <button
              type="button"
              class="flex min-h-12 items-center justify-between gap-3 rounded-lg border bg-background/50 p-3 text-left transition-colors hover:bg-muted/50 cursor-pointer"
              @click="activeTab = 'oidc'"
            >
              <div class="flex min-w-0 items-center gap-2.5">
                <KeyRound class="size-4 shrink-0 text-muted-foreground" />
                <div class="min-w-0">
                  <div class="text-sm font-medium">{{ t('settingsAuth.oidcOverviewTitle') }}</div>
                  <div class="truncate text-xs text-muted-foreground">{{ t('settingsAuth.oidcOverviewDesc') }}</div>
                </div>
              </div>
              <Badge
                :variant="savedEnabled.oidc ? 'secondary' : 'outline'"
                class="shrink-0 text-[10px]"
                :class="savedEnabled.oidc ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.oidc ? t('settingsAuth.enabledBadge') : t('settingsAuth.disabledBadge') }}
              </Badge>
            </button>

            <button
              type="button"
              class="flex min-h-12 items-center justify-between gap-3 rounded-lg border bg-background/50 p-3 text-left transition-colors hover:bg-muted/50 cursor-pointer"
              @click="activeTab = 'plex'"
            >
              <div class="flex min-w-0 items-center gap-2.5">
                <Play class="size-4 shrink-0 text-muted-foreground" />
                <div class="min-w-0">
                  <div class="text-sm font-medium">{{ t('settingsAuth.plexOverviewTitle') }}</div>
                  <div class="truncate text-xs text-muted-foreground">{{ t('settingsAuth.plexOverviewDesc') }}</div>
                </div>
              </div>
              <Badge
                :variant="savedEnabled.plex ? 'secondary' : 'outline'"
                class="shrink-0 text-[10px]"
                :class="savedEnabled.plex ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.plex ? t('settingsAuth.enabledBadge') : t('settingsAuth.disabledBadge') }}
              </Badge>
            </button>

            <button
              type="button"
              class="flex min-h-12 items-center justify-between gap-3 rounded-lg border bg-background/50 p-3 text-left transition-colors hover:bg-muted/50 cursor-pointer"
              @click="activeTab = 'jellyfin'"
            >
              <div class="flex min-w-0 items-center gap-2.5">
                <Tv class="size-4 shrink-0 text-muted-foreground" />
                <div class="min-w-0">
                  <div class="text-sm font-medium">{{ t('settingsAuth.jellyfinOverviewTitle') }}</div>
                  <div class="truncate text-xs text-muted-foreground">{{ t('settingsAuth.jellyfinOverviewDesc') }}</div>
                </div>
              </div>
              <Badge
                :variant="savedEnabled.jellyfin ? 'secondary' : 'outline'"
                class="shrink-0 text-[10px]"
                :class="savedEnabled.jellyfin ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.jellyfin ? t('settingsAuth.enabledBadge') : t('settingsAuth.disabledBadge') }}
              </Badge>
            </button>

            <button
              type="button"
              class="flex min-h-12 items-center justify-between gap-3 rounded-lg border bg-background/50 p-3 text-left transition-colors hover:bg-muted/50 cursor-pointer"
              @click="activeTab = 'forward_auth'"
            >
              <div class="flex min-w-0 items-center gap-2.5">
                <ShieldAlert class="size-4 shrink-0 text-muted-foreground" />
                <div class="min-w-0">
                  <div class="text-sm font-medium">{{ t('settingsAuth.forwardAuthOverviewTitle') }}</div>
                  <div class="truncate text-xs text-muted-foreground">{{ t('settingsAuth.forwardAuthOverviewDesc') }}</div>
                </div>
              </div>
              <Badge
                :variant="savedEnabled.forward_auth ? 'secondary' : 'outline'"
                class="shrink-0 text-[10px]"
                :class="savedEnabled.forward_auth ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.forward_auth ? t('settingsAuth.enabledBadge') : t('settingsAuth.disabledBadge') }}
              </Badge>
            </button>
          </CardContent>
        </Card>
      </div>

      <!-- TAB 2: OIDC -->
      <Card v-else-if="activeTab === 'oidc'">
        <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <KeyRound class="size-4 shrink-0 text-muted-foreground" />
              {{ t('settingsAuth.oidcCardTitle') }}
              <Badge
                :variant="savedEnabled.oidc ? 'secondary' : 'outline'"
                class="text-[10px]"
                :class="savedEnabled.oidc ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.oidc ? t('settingsAuth.enabledBadge') : t('settingsAuth.disabledBadge') }}
              </Badge>
              <Badge v-if="oidcDirty" variant="outline" class="border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300">
                {{ t('settingsAuth.unsavedChanges') }}
              </Badge>
            </CardTitle>
            <CardDescription>
              {{ t('settingsAuth.oidcCardDesc') }}
            </CardDescription>
          </div>

          <label class="inline-flex min-h-10 shrink-0 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
            <input
              v-model="settings.oidc.enabled"
              type="checkbox"
              :aria-label="t('settingsAuth.enableOidcAria')"
              class="size-4 cursor-pointer rounded accent-primary"
            />
            <span class="text-xs text-muted-foreground sm:hidden">{{ t('settingsAuth.enabledBadge') }}</span>
          </label>
        </CardHeader>

        <CardContent v-if="settings.oidc.enabled" class="space-y-4 border-t p-4 sm:p-6">
          <!-- Redirect / Callback URI helper -->
          <div class="rounded-md border bg-muted/40 p-3">
            <div class="mb-1 text-xs font-medium text-foreground">{{ t('settingsAuth.redirectUriLabel') }}</div>
            <div class="flex items-start justify-between gap-2">
              <div class="min-w-0 flex-1">
                <code class="block break-all font-mono text-xs text-muted-foreground">{{ oidcCallbackUrl }}</code>
              </div>
              <Button
                type="button"
                size="sm"
                variant="outline"
                class="h-9 sm:h-7 shrink-0"
                @click="copyOidcCallback"
              >
                <Check v-if="copiedCallback" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
                <Copy v-else class="size-3.5" />
                {{ copiedCallback ? t('settingsAuth.copied') : t('settingsAuth.copy') }}
              </Button>
            </div>
          </div>

          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="oidc-issuer">{{ t('settingsAuth.issuerUrlLabel') }}</Label>
              <Input
                id="oidc-issuer"
                v-model="settings.oidc.issuer_url"
                class="text-base sm:text-sm"
                placeholder="https://auth.example.com/application/o/marquee/"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="oidc-button-label">{{ t('settingsAuth.buttonLabelLabel') }}</Label>
              <Input
                id="oidc-button-label"
                v-model="settings.oidc.button_label"
                class="text-base sm:text-sm"
                :placeholder="t('settingsAuth.buttonLabelPlaceholder')"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="oidc-client-id">{{ t('settingsAuth.clientIdLabel') }}</Label>
              <Input
                id="oidc-client-id"
                v-model="settings.oidc.client_id"
                class="text-base sm:text-sm"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="oidc-client-secret">
                {{ t('settingsAuth.clientSecretLabel') }}
                <Badge v-if="settings.oidc.has_client_secret && !clearOidcSecret" variant="secondary" class="ml-1 text-[10px]">
                  {{ t('settingsAuth.savedEncryptedBadge') }}
                </Badge>
                <Badge v-else-if="clearOidcSecret" variant="outline" class="ml-1 border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300">
                  {{ t('settingsAuth.willClearOnSaveBadge') }}
                </Badge>
              </Label>
              <div class="flex items-center gap-2">
                <div class="relative min-w-0 flex-1">
                  <Input
                    id="oidc-client-secret"
                    v-model="oidcSecretInput"
                    :type="showOidcSecret ? 'text' : 'password'"
                    class="pr-10 text-base sm:text-sm"
                    :placeholder="
                      clearOidcSecret
                        ? t('settingsAuth.secretPlaceholderClear')
                        : t('settingsAuth.secretPlaceholderKeep')
                    "
                    @input="clearOidcSecret = false"
                  />
                  <button
                    type="button"
                    class="absolute inset-y-0 right-0 flex w-10 items-center justify-center text-muted-foreground hover:text-foreground cursor-pointer"
                    :aria-label="showOidcSecret ? t('settingsAuth.hideSecretAria') : t('settingsAuth.showSecretAria')"
                    @click="showOidcSecret = !showOidcSecret"
                  >
                    <EyeOff v-if="showOidcSecret" class="size-4" />
                    <Eye v-else class="size-4" />
                  </button>
                </div>
                <Button
                  v-if="settings.oidc.has_client_secret && !clearOidcSecret"
                  type="button"
                  size="sm"
                  variant="outline"
                  class="h-10 sm:h-9 shrink-0"
                  @click="clearOidcSecret = true; oidcSecretInput = ''"
                >
                  {{ t('settingsAuth.clear') }}
                </Button>
                <Button
                  v-else-if="clearOidcSecret"
                  type="button"
                  size="sm"
                  variant="ghost"
                  class="h-10 sm:h-9 shrink-0"
                  @click="clearOidcSecret = false"
                >
                  <Undo2 class="size-3.5" />
                  {{ t('settingsAuth.undo') }}
                </Button>
              </div>
            </div>
            <div class="space-y-1.5">
              <Label for="oidc-default-role">{{ t('settingsAuth.defaultRoleLabel') }}</Label>
              <select
                id="oidc-default-role"
                v-model="settings.oidc.default_role"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
              </select>
            </div>
            <div class="flex items-end pb-1">
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
                <input v-model="settings.oidc.auto_provision" type="checkbox" class="size-4 rounded accent-primary" />
                {{ t('settingsAuth.autoProvisionLabel') }}
              </label>
            </div>
          </div>

          <!-- Collapsible Advanced -->
          <div>
            <button
              type="button"
              class="inline-flex min-h-10 items-center gap-1 text-xs font-medium text-muted-foreground hover:text-foreground cursor-pointer sm:min-h-0"
              @click="showOidcAdvanced = !showOidcAdvanced"
            >
              <ChevronDown
                class="size-3.5 transition-transform"
                :class="{ 'rotate-180': showOidcAdvanced }"
              />
              {{ t('settingsAuth.advancedOidcOptions') }}
            </button>
            <div v-if="showOidcAdvanced" class="mt-3 grid grid-cols-1 gap-4 rounded-md border bg-background/50 p-3 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label for="oidc-scopes">{{ t('settingsAuth.scopesLabel') }}</Label>
                <Input id="oidc-scopes" v-model="settings.oidc.scopes" class="text-base sm:text-sm" />
              </div>
              <div class="space-y-1.5">
                <Label for="oidc-group-claim">{{ t('settingsAuth.groupClaimLabel') }}</Label>
                <Input
                  id="oidc-group-claim"
                  v-model="settings.oidc.group_claim"
                  class="text-base sm:text-sm"
                  placeholder="groups"
                />
              </div>
              <div class="space-y-2 border-t pt-3 sm:col-span-2">
                <div>
                  <Label class="text-xs">{{ t('settingsAuth.groupRoleMappingLabel') }}</Label>
                  <p class="text-[11px] text-muted-foreground">
                    {{ t('settingsAuth.oidcGroupRoleHint') }}
                  </p>
                </div>
                <div
                  v-if="Object.keys(settings.oidc.group_role_map || {}).length > 0"
                  class="space-y-1.5"
                >
                  <div
                    v-for="(roleName, groupName) in settings.oidc.group_role_map"
                    :key="groupName"
                    class="flex flex-wrap items-center gap-2 rounded-md border bg-background px-2.5 py-1.5 text-xs"
                  >
                    <code class="min-w-0 flex-1 break-all font-mono">{{ groupName }}</code>
                    <select
                      :value="roleName"
                      :aria-label="t('settingsAuth.mappedRoleAria')"
                      class="h-10 sm:h-7 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                      @change="updateGroupRoleMapping('oidc', String(groupName), ($event.target as HTMLSelectElement).value)"
                    >
                      <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
                    </select>
                    <Button
                      type="button"
                      size="icon"
                      variant="ghost"
                      class="size-10 sm:size-7 shrink-0"
                      :aria-label="t('settingsAuth.removeOidcGroupAria', { group: String(groupName) })"
                      @click="removeGroupRoleMapping('oidc', String(groupName))"
                    >
                      <X class="size-3.5 text-destructive" />
                    </Button>
                  </div>
                </div>
                <div class="flex flex-wrap items-center gap-2">
                  <Input
                    v-model="newOidcGroup"
                    :placeholder="t('settingsAuth.oidcGroupPlaceholder')"
                    class="h-10 sm:h-8 min-w-0 flex-1 text-base sm:text-xs"
                    @keyup.enter.prevent="addGroupRoleMapping('oidc')"
                  />
                  <select
                    v-model="newOidcRole"
                    :aria-label="t('settingsAuth.newOidcRoleAria')"
                    class="h-10 sm:h-8 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  >
                    <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
                  </select>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    class="h-10 sm:h-8 shrink-0"
                    :disabled="!newOidcGroup.trim()"
                    @click="addGroupRoleMapping('oidc')"
                  >
                    <Plus class="size-3.5" />
                    {{ t('settingsAuth.add') }}
                  </Button>
                </div>
              </div>
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-xs text-muted-foreground sm:col-span-2 sm:min-h-0">
                <input v-model="settings.oidc.allow_insecure_tls" type="checkbox" class="size-4 rounded accent-primary" />
                {{ t('settingsAuth.allowInsecureTlsProvider') }}
              </label>
            </div>
          </div>

          <div
            v-if="discoveryResult"
            class="break-all rounded-md border border-emerald-500/30 bg-emerald-500/10 p-2.5 text-xs text-emerald-700 dark:text-emerald-300"
          >
            {{ discoveryResult }}
          </div>

          <div class="flex flex-wrap gap-2">
            <Button size="sm" class="h-10 sm:h-8" :disabled="savingOidc" @click="saveOidc">
              {{ savingOidc ? t('common.saving') : t('settingsAuth.saveOidc') }}
            </Button>
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              :disabled="testingOidc || !settings.oidc.issuer_url.trim()"
              @click="testOidcDiscovery"
            >
              {{ testingOidc ? t('settingsAuth.testing') : t('settingsAuth.testDiscovery') }}
            </Button>
          </div>
        </CardContent>

        <CardContent
          v-else-if="savedEnabled.oidc"
          class="flex flex-col gap-3 border-t p-4 text-xs text-muted-foreground sm:flex-row sm:items-center sm:justify-between sm:p-6"
        >
          <span>{{ t('settingsAuth.oidcDisablePending') }}</span>
          <div class="flex flex-wrap gap-2 shrink-0">
            <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="settings.oidc.enabled = true">{{ t('common.cancel') }}</Button>
            <Button size="sm" variant="destructive" class="h-10 sm:h-8" :disabled="savingOidc" @click="saveOidc">
              {{ savingOidc ? t('settingsAuth.disabling') : t('settingsAuth.disableOidc') }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <!-- TAB 3: Plex -->
      <Card v-else-if="activeTab === 'plex'">
        <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <Play class="size-4 shrink-0 text-muted-foreground" />
              {{ t('settingsAuth.plexCardTitle') }}
              <Badge
                :variant="savedEnabled.plex ? 'secondary' : 'outline'"
                class="text-[10px]"
                :class="savedEnabled.plex ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.plex ? t('settingsAuth.enabledBadge') : t('settingsAuth.disabledBadge') }}
              </Badge>
              <Badge v-if="plexDirty" variant="outline" class="border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300">
                {{ t('settingsAuth.unsavedChanges') }}
              </Badge>
            </CardTitle>
            <CardDescription>
              {{ t('settingsAuth.plexCardDesc') }}
            </CardDescription>
          </div>

          <label class="inline-flex min-h-10 shrink-0 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
            <input
              v-model="settings.plex.enabled"
              type="checkbox"
              :aria-label="t('settingsAuth.enablePlexAria')"
              class="size-4 cursor-pointer rounded accent-primary"
            />
            <span class="text-xs text-muted-foreground sm:hidden">{{ t('settingsAuth.enabledBadge') }}</span>
          </label>
        </CardHeader>

        <CardContent v-if="settings.plex.enabled" class="space-y-4 border-t p-4 sm:p-6">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="plex-machine-id">
                {{ t('settingsAuth.pmsMachineIdLabel') }} <span class="text-destructive">*</span>
              </Label>
              <Input
                id="plex-machine-id"
                v-model="settings.plex.server_machine_id"
                class="text-base sm:text-sm"
                :placeholder="t('settingsAuth.pmsMachineIdPlaceholder')"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="plex-default-role">{{ t('settingsAuth.plexDefaultRoleLabel') }}</Label>
              <select
                id="plex-default-role"
                v-model="settings.plex.default_role"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
              </select>
            </div>
          </div>

          <div
            v-if="plexMissingMachineId"
            class="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-800 dark:text-amber-300"
          >
            <strong>{{ t('settingsAuth.plexMissingMachinePrefix') }}</strong>
            {{ t('settingsAuth.plexMissingMachineBeforeEm') }}
            <em>{{ t('settingsAuth.pmsMachineIdLabel') }}</em>
            {{ t('settingsAuth.plexMissingMachineAfterEm') }}
            <strong>{{ t('settingsAuth.plexMissingMachineSettingsPath') }}</strong>
            {{ t('settingsAuth.plexMissingMachineBeforeCode') }}<code class="font-mono">machineIdentifier</code>{{ t('settingsAuth.plexMissingMachineAfterCode') }}
          </div>

          <div class="flex flex-wrap gap-x-6 gap-y-2">
            <label
              class="flex min-h-10 items-center gap-2 text-sm sm:min-h-0"
              :class="!plexMissingMachineId ? 'cursor-pointer' : 'cursor-not-allowed opacity-60'"
            >
              <input
                v-model="settings.plex.allow_shared_users"
                type="checkbox"
                class="size-4 rounded accent-primary"
                :disabled="plexMissingMachineId"
              />
              {{ t('settingsAuth.allowSharedPlexUsers') }}
            </label>
            <label class="flex min-h-10 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
              <input v-model="settings.plex.auto_provision" type="checkbox" class="size-4 rounded accent-primary" />
              {{ t('settingsAuth.autoProvisionLabel') }}
            </label>
          </div>

          <Button size="sm" class="h-10 sm:h-8" :disabled="savingPlex || plexMissingMachineId" @click="savePlex">
            {{ savingPlex ? t('common.saving') : t('settingsAuth.savePlex') }}
          </Button>
        </CardContent>

        <CardContent
          v-else-if="savedEnabled.plex"
          class="flex flex-col gap-3 border-t p-4 text-xs text-muted-foreground sm:flex-row sm:items-center sm:justify-between sm:p-6"
        >
          <span>{{ t('settingsAuth.plexDisablePending') }}</span>
          <div class="flex flex-wrap gap-2 shrink-0">
            <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="settings.plex.enabled = true">{{ t('common.cancel') }}</Button>
            <Button size="sm" variant="destructive" class="h-10 sm:h-8" :disabled="savingPlex" @click="savePlex">
              {{ savingPlex ? t('settingsAuth.disabling') : t('settingsAuth.disablePlex') }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <!-- TAB 4: Jellyfin / Emby -->
      <Card v-else-if="activeTab === 'jellyfin'">
        <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <Tv class="size-4 shrink-0 text-muted-foreground" />
              {{ t('settingsAuth.jellyfinCardTitle') }}
              <Badge
                :variant="savedEnabled.jellyfin ? 'secondary' : 'outline'"
                class="text-[10px]"
                :class="savedEnabled.jellyfin ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.jellyfin ? t('settingsAuth.enabledBadge') : t('settingsAuth.disabledBadge') }}
              </Badge>
              <Badge v-if="jellyfinDirty" variant="outline" class="border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300">
                {{ t('settingsAuth.unsavedChanges') }}
              </Badge>
            </CardTitle>
            <CardDescription>
              {{ t('settingsAuth.jellyfinCardDesc') }}
            </CardDescription>
          </div>

          <label class="inline-flex min-h-10 shrink-0 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
            <input
              v-model="settings.jellyfin.enabled"
              type="checkbox"
              :aria-label="t('settingsAuth.enableJellyfinAria')"
              class="size-4 cursor-pointer rounded accent-primary"
            />
            <span class="text-xs text-muted-foreground sm:hidden">{{ t('settingsAuth.enabledBadge') }}</span>
          </label>
        </CardHeader>

        <CardContent v-if="settings.jellyfin.enabled" class="space-y-4 border-t p-4 sm:p-6">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="jf-server-type">{{ t('settingsAuth.serverTypeLabel') }}</Label>
              <select
                id="jf-server-type"
                v-model="settings.jellyfin.server_type"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option value="jellyfin">Jellyfin</option>
                <option value="emby">Emby</option>
              </select>
            </div>
            <div class="space-y-1.5">
              <Label for="jf-server-url">{{ t('settingsAuth.serverUrlLabel') }}</Label>
              <Input
                id="jf-server-url"
                v-model="settings.jellyfin.server_url"
                class="text-base sm:text-sm"
                placeholder="http://jellyfin:8096"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="jf-default-role">{{ t('settingsAuth.jellyfinDefaultRoleLabel') }}</Label>
              <select
                id="jf-default-role"
                v-model="settings.jellyfin.default_role"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
              </select>
              <p class="text-[11px] text-muted-foreground">
                {{ t('settingsAuth.jellyfinAdminNotePrefix') }}
                <strong>{{ t('settingsAuth.jellyfinAdminNoteStrong') }}</strong>
                {{ t('settingsAuth.jellyfinAdminNoteSuffix') }}
              </p>
            </div>
            <div class="flex items-end pb-1">
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
                <input v-model="settings.jellyfin.auto_provision" type="checkbox" class="size-4 rounded accent-primary" />
                {{ t('settingsAuth.autoProvisionLabel') }}
              </label>
            </div>
          </div>

          <div>
            <button
              type="button"
              class="inline-flex min-h-10 items-center gap-1 text-xs font-medium text-muted-foreground hover:text-foreground cursor-pointer sm:min-h-0"
              @click="showJellyfinAdvanced = !showJellyfinAdvanced"
            >
              <ChevronDown
                class="size-3.5 transition-transform"
                :class="{ 'rotate-180': showJellyfinAdvanced }"
              />
              {{ t('settingsAuth.advancedOptions') }}
            </button>
            <div v-if="showJellyfinAdvanced" class="mt-3 rounded-md border bg-background/50 p-3">
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-xs text-muted-foreground sm:min-h-0">
                <input v-model="settings.jellyfin.allow_insecure_tls" type="checkbox" class="size-4 rounded accent-primary" />
                {{ t('settingsAuth.allowInsecureTls') }}
              </label>
            </div>
          </div>

          <div
            v-if="jellyfinResult"
            class="rounded-md border border-emerald-500/30 bg-emerald-500/10 p-2.5 text-xs text-emerald-700 dark:text-emerald-300"
          >
            {{ jellyfinResult }}
          </div>

          <div class="flex flex-wrap gap-2">
            <Button size="sm" class="h-10 sm:h-8" :disabled="savingJellyfin" @click="saveJellyfin">
              {{ savingJellyfin ? t('common.saving') : t('settingsAuth.saveJellyfin') }}
            </Button>
            <Button
              size="sm"
              variant="outline"
              class="h-10 sm:h-8"
              :disabled="testingJellyfin || !settings.jellyfin.server_url.trim()"
              @click="testJellyfin"
            >
              {{ testingJellyfin ? t('settingsAuth.testing') : t('settingsAuth.testConnection') }}
            </Button>
          </div>
        </CardContent>

        <CardContent
          v-else-if="savedEnabled.jellyfin"
          class="flex flex-col gap-3 border-t p-4 text-xs text-muted-foreground sm:flex-row sm:items-center sm:justify-between sm:p-6"
        >
          <span>{{ t('settingsAuth.jellyfinDisablePending') }}</span>
          <div class="flex flex-wrap gap-2 shrink-0">
            <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="settings.jellyfin.enabled = true">{{ t('common.cancel') }}</Button>
            <Button size="sm" variant="destructive" class="h-10 sm:h-8" :disabled="savingJellyfin" @click="saveJellyfin">
              {{ savingJellyfin ? t('settingsAuth.disabling') : t('settingsAuth.disableJellyfin') }}
            </Button>
          </div>
        </CardContent>
      </Card>

      <!-- TAB 5: Forward-Auth -->
      <Card v-else-if="activeTab === 'forward_auth'">
        <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <ShieldAlert class="size-4 shrink-0 text-muted-foreground" />
              {{ t('settingsAuth.forwardAuthCardTitle') }}
              <Badge
                :variant="savedEnabled.forward_auth ? 'secondary' : 'outline'"
                class="text-[10px]"
                :class="savedEnabled.forward_auth ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400' : 'text-muted-foreground'"
              >
                {{ savedEnabled.forward_auth ? t('settingsAuth.enabledBadge') : t('settingsAuth.disabledBadge') }}
              </Badge>
              <Badge
                v-if="!settings.trusted_proxies_configured"
                variant="outline"
                class="border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300"
              >
                {{ t('settingsAuth.requiresTrustedProxiesBadge') }}
              </Badge>
              <Badge v-if="forwardAuthDirty" variant="outline" class="border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300">
                {{ t('settingsAuth.unsavedChanges') }}
              </Badge>
            </CardTitle>
            <CardDescription>
              {{ t('settingsAuth.forwardAuthCardDesc') }}
            </CardDescription>
          </div>

          <label
            class="inline-flex min-h-10 shrink-0 items-center gap-2 text-sm sm:min-h-0"
            :class="settings.trusted_proxies_configured ? 'cursor-pointer' : 'cursor-not-allowed opacity-50'"
          >
            <input
              v-model="settings.forward_auth.enabled"
              type="checkbox"
              :aria-label="t('settingsAuth.enableForwardAuthAria')"
              class="size-4 rounded accent-primary"
              :disabled="!settings.trusted_proxies_configured"
            />
            <span class="text-xs text-muted-foreground sm:hidden">{{ t('settingsAuth.enabledBadge') }}</span>
          </label>
        </CardHeader>

        <CardContent
          v-if="!settings.trusted_proxies_configured && !settings.forward_auth.enabled"
          class="border-t p-4 sm:p-6"
        >
          <div class="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-800 dark:text-amber-300">
            <strong>{{ t('settingsAuth.forwardAuthActionRequired') }}</strong>
            {{ t('settingsAuth.forwardAuthConfigurePrefix') }}
            <code class="font-mono">TRUSTED_PROXIES</code>
            {{ t('settingsAuth.forwardAuthConfigureIn') }}
            <strong>{{ t('settingsAuth.forwardAuthSettingsPath') }}</strong>
            {{ t('settingsAuth.forwardAuthConfigureSuffix') }}
            <code class="font-mono">0.0.0.0/0</code>
            {{ t('settingsAuth.forwardAuthWildcardSuffix') }}
          </div>
        </CardContent>

        <CardContent v-if="settings.forward_auth.enabled" class="space-y-4 border-t p-4 sm:p-6">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="fa-preset">{{ t('settingsAuth.proxyPresetLabel') }}</Label>
              <select
                id="fa-preset"
                v-model="settings.forward_auth.preset"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option value="authelia">{{ t('settingsAuth.presets.authelia') }}</option>
                <option value="authentik">{{ t('settingsAuth.presets.authentik') }}</option>
                <option value="pangolin">{{ t('settingsAuth.presets.pangolin') }}</option>
                <option value="tailscale">{{ t('settingsAuth.presets.tailscale') }}</option>
                <option value="cloudflare">{{ t('settingsAuth.presets.cloudflare') }}</option>
                <option value="custom">{{ t('settingsAuth.presets.custom') }}</option>
              </select>
            </div>
            <div class="space-y-1.5">
              <Label for="fa-default-role">{{ t('settingsAuth.defaultRoleLabel') }}</Label>
              <select
                id="fa-default-role"
                v-model="settings.forward_auth.default_role"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
              >
                <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
              </select>
            </div>
          </div>

          <div v-if="settings.forward_auth.preset === 'cloudflare'" class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="fa-cf-domain">{{ t('settingsAuth.cfTeamDomainLabel') }}</Label>
              <Input
                id="fa-cf-domain"
                v-model="settings.forward_auth.cf_team_domain"
                class="text-base sm:text-sm"
                placeholder="https://myteam.cloudflareaccess.com"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="fa-cf-aud">{{ t('settingsAuth.cfAudienceTagLabel') }}</Label>
              <Input
                id="fa-cf-aud"
                v-model="settings.forward_auth.cf_audience_tag"
                class="text-base sm:text-sm"
              />
            </div>
            <div class="space-y-2 sm:col-span-2">
              <label class="flex min-h-10 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
                <input v-model="settings.forward_auth.cf_verify_jwt" type="checkbox" class="size-4 rounded accent-primary" />
                <span>
                  {{ t('settingsAuth.cfVerifyJwtPrefix') }}
                  <code class="font-mono text-xs">Cf-Access-Jwt-Assertion</code>
                  {{ t('settingsAuth.cfVerifyJwtSuffix') }}
                </span>
              </label>
              <div
                v-if="!settings.forward_auth.cf_verify_jwt"
                class="rounded-md border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-800 dark:text-amber-300"
              >
                {{ t('settingsAuth.cfVerifyWarningPrefix') }}
                <code>TRUSTED_PROXIES</code>
                {{ t('settingsAuth.cfVerifyWarningSuffix') }}
              </div>
            </div>
          </div>

          <div v-if="settings.forward_auth.preset === 'custom'" class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="fa-user-header">{{ t('settingsAuth.userHeaderLabel') }}</Label>
              <Input
                id="fa-user-header"
                v-model="settings.forward_auth.user_header"
                class="text-base sm:text-sm"
                placeholder="Remote-User"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="fa-email-header">{{ t('settingsAuth.emailHeaderLabel') }}</Label>
              <Input
                id="fa-email-header"
                v-model="settings.forward_auth.email_header"
                class="text-base sm:text-sm"
                placeholder="Remote-Email"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="fa-groups-header">{{ t('settingsAuth.groupsHeaderLabel') }}</Label>
              <Input
                id="fa-groups-header"
                v-model="settings.forward_auth.groups_header"
                class="text-base sm:text-sm"
                placeholder="Remote-Groups"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="fa-group-delim">{{ t('settingsAuth.groupDelimiterLabel') }}</Label>
              <Input
                id="fa-group-delim"
                v-model="settings.forward_auth.group_delimiter"
                class="text-base sm:text-sm"
                placeholder=","
              />
            </div>
          </div>

          <div class="space-y-2 rounded-md border bg-background/50 p-3">
            <div>
              <Label class="text-xs">{{ t('settingsAuth.groupRoleMappingLabel') }}</Label>
              <p class="text-[11px] text-muted-foreground">
                {{ t('settingsAuth.forwardAuthGroupRoleHint') }}
              </p>
            </div>
            <div
              v-if="Object.keys(settings.forward_auth.group_role_map || {}).length > 0"
              class="space-y-1.5"
            >
              <div
                v-for="(roleName, groupName) in settings.forward_auth.group_role_map"
                :key="groupName"
                class="flex flex-wrap items-center gap-2 rounded-md border bg-background px-2.5 py-1.5 text-xs"
              >
                <code class="min-w-0 flex-1 break-all font-mono">{{ groupName }}</code>
                <select
                  :value="roleName"
                  :aria-label="t('settingsAuth.mappedRoleAria')"
                  class="h-10 sm:h-7 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  @change="updateGroupRoleMapping('forward_auth', String(groupName), ($event.target as HTMLSelectElement).value)"
                >
                  <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
                </select>
                <Button
                  type="button"
                  size="icon"
                  variant="ghost"
                  class="size-10 sm:size-7 shrink-0"
                  :aria-label="t('settingsAuth.removeFaGroupAria', { group: String(groupName) })"
                  @click="removeGroupRoleMapping('forward_auth', String(groupName))"
                >
                  <X class="size-3.5 text-destructive" />
                </Button>
              </div>
            </div>
            <div class="flex flex-wrap items-center gap-2">
              <Input
                v-model="newFaGroup"
                :placeholder="t('settingsAuth.faGroupPlaceholder')"
                class="h-10 sm:h-8 min-w-0 flex-1 text-base sm:text-xs"
                @keyup.enter.prevent="addGroupRoleMapping('forward_auth')"
              />
              <select
                v-model="newFaRole"
                :aria-label="t('settingsAuth.newFaRoleAria')"
                class="h-10 sm:h-8 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
              >
                <option v-for="r in availableRoles" :key="r" :value="r">{{ r }}</option>
              </select>
              <Button
                type="button"
                size="sm"
                variant="outline"
                class="h-10 sm:h-8 shrink-0"
                :disabled="!newFaGroup.trim()"
                @click="addGroupRoleMapping('forward_auth')"
              >
                <Plus class="size-3.5" />
                {{ t('settingsAuth.add') }}
              </Button>
            </div>
          </div>

          <label class="flex min-h-10 cursor-pointer items-center gap-2 text-sm sm:min-h-0">
            <input v-model="settings.forward_auth.auto_provision" type="checkbox" class="size-4 rounded accent-primary" />
            {{ t('settingsAuth.autoProvisionLabel') }}
          </label>

          <Button size="sm" class="h-10 sm:h-8" :disabled="savingForwardAuth" @click="saveForwardAuth">
            {{ savingForwardAuth ? t('common.saving') : t('settingsAuth.saveForwardAuth') }}
          </Button>
        </CardContent>

        <CardContent
          v-else-if="savedEnabled.forward_auth"
          class="flex flex-col gap-3 border-t p-4 text-xs text-muted-foreground sm:flex-row sm:items-center sm:justify-between sm:p-6"
        >
          <span>{{ t('settingsAuth.forwardAuthDisablePending') }}</span>
          <div class="flex flex-wrap gap-2 shrink-0">
            <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="settings.forward_auth.enabled = true">{{ t('common.cancel') }}</Button>
            <Button size="sm" variant="destructive" class="h-10 sm:h-8" :disabled="savingForwardAuth" @click="saveForwardAuth">
              {{ savingForwardAuth ? t('settingsAuth.disabling') : t('settingsAuth.disableForwardAuth') }}
            </Button>
          </div>
        </CardContent>
      </Card>
    </template>
  </div>
</template>

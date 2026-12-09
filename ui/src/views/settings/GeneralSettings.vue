<script setup lang="ts">
import {
  Activity,
  Check,
  CircleCheck,
  Copy,
  Globe,
  Info,
  Link2,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  TriangleAlert,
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

const { t } = useI18n()

type GeneralTabId = 'proxy' | 'diagnostics'

interface ObservedProxyHeaders {
  host: string | null
  x_forwarded_for: string | null
  x_forwarded_proto: string | null
  x_forwarded_host: string | null
  cf_connecting_ip: string | null
}

interface GeneralSettings {
  public_url: string | null
  base_path: string
  mounted_base_path: string
  trusted_proxies: string[]
  frame_ancestors: string
  config_dir: string
  database_engine: string
  secret_key_source: string
  postgres_key_warning: boolean
  loaded_ca_certs: string[]
  observed_peer_ip: string
  effective_client_ip: string
  effective_origin: string | null
  is_https: boolean
  matched_trusted_proxy: boolean
  observed_headers: ObservedProxyHeaders
  outbound_proxy_configured: boolean
}

interface ProxyDiagnostics {
  detected_forward_auth_headers: Record<string, string>
  oidc_callback_url: string
  plex_callback_url: string
  suggestions: string[]
}

interface ProxyPreset {
  id: string
  label: string
  cidrs: string
  tip: string
  snippet?: string
}

const proxyPresets = computed<ProxyPreset[]>(() => [
  {
    id: 'direct',
    label: t('settingsGeneral.presets.directLabel'),
    cidrs: '',
    tip: t('settingsGeneral.presets.directTip'),
  },
  {
    id: 'pangolin',
    label: t('settingsGeneral.presets.pangolinLabel'),
    cidrs: '127.0.0.1/32,172.16.0.0/12,10.0.0.0/8,192.168.0.0/16',
    tip: t('settingsGeneral.presets.pangolinTip'),
  },
  {
    id: 'npm',
    label: t('settingsGeneral.presets.npmLabel'),
    cidrs: '127.0.0.1/32,172.16.0.0/12,10.0.0.0/8,192.168.0.0/16',
    tip: t('settingsGeneral.presets.npmTip'),
    snippet:
      'proxy_set_header X-Forwarded-Proto $scheme;\nproxy_set_header X-Forwarded-Host $host;\nproxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;',
  },
  {
    id: 'caddy',
    label: t('settingsGeneral.presets.caddyLabel'),
    cidrs: '127.0.0.1/32,172.16.0.0/12',
    tip: t('settingsGeneral.presets.caddyTip'),
    snippet: 'marquee.yourdomain.com {\n    reverse_proxy marquee:9898\n}',
  },
  {
    id: 'traefik',
    label: t('settingsGeneral.presets.traefikLabel'),
    cidrs: '127.0.0.1/32,172.16.0.0/12,10.0.0.0/8',
    tip: t('settingsGeneral.presets.traefikTip'),
  },
  {
    id: 'cloudflare',
    label: t('settingsGeneral.presets.cloudflareLabel'),
    cidrs: '127.0.0.1/32,172.16.0.0/12,10.0.0.0/8,192.168.0.0/16',
    tip: t('settingsGeneral.presets.cloudflareTip'),
  },
  {
    id: 'tailscale',
    label: t('settingsGeneral.presets.tailscaleLabel'),
    cidrs: '127.0.0.1/32,::1/128,172.16.0.0/12',
    tip: t('settingsGeneral.presets.tailscaleTip'),
  },
  {
    id: 'custom',
    label: t('settingsGeneral.presets.customLabel'),
    cidrs: '',
    tip: t('settingsGeneral.presets.customTip'),
  },
])

const tabs = computed<PageTabItem<GeneralTabId>[]>(() => [
  { id: 'proxy', label: t('settingsGeneral.tabProxy'), icon: Globe },
  { id: 'diagnostics', label: t('settingsGeneral.tabDiagnostics'), icon: Activity },
])

const activeTab = ref<GeneralTabId>('proxy')
const loading = ref(true)
const refreshing = ref(false)
const data = ref<GeneralSettings | null>(null)
const diag = ref<ProxyDiagnostics | null>(null)
const selectedPreset = ref<string>('custom')
const publicUrlInput = ref('')
const trustedProxiesInput = ref('')
const frameAncestorsInput = ref("'none'")
const saving = ref(false)
const copiedSnippet = ref(false)
const copiedCallbackKey = ref<string | null>(null)
const notice = ref<string | null>(null)
const error = ref<string | null>(null)

const activePreset = computed(
  () =>
    proxyPresets.value.find((p) => p.id === selectedPreset.value) ??
    proxyPresets.value[proxyPresets.value.length - 1],
)

const isDirty = computed(() => {
  if (!data.value) return false
  return (
    publicUrlInput.value.trim() !== (data.value.public_url ?? '') ||
    trustedProxiesInput.value.trim() !== data.value.trusted_proxies.join(',') ||
    (frameAncestorsInput.value.trim() || "'none'") !== data.value.frame_ancestors
  )
})

const restartRequiredForSubpath = computed(() => {
  if (!data.value) return false
  return data.value.base_path !== data.value.mounted_base_path
})

const headerRows = computed(() => {
  const h = data.value?.observed_headers
  if (!h) return []
  return [
    { name: 'Host', value: h.host },
    { name: 'X-Forwarded-For', value: h.x_forwarded_for },
    { name: 'X-Forwarded-Proto', value: h.x_forwarded_proto },
    { name: 'X-Forwarded-Host', value: h.x_forwarded_host },
    { name: 'CF-Connecting-IP', value: h.cf_connecting_ip },
  ]
})

const PROXY_PRESET_STORAGE_KEY = 'marquee.proxy_preset'

function syncFormFromData(res: GeneralSettings) {
  publicUrlInput.value = res.public_url ?? ''
  trustedProxiesInput.value = res.trusted_proxies.join(',')
  frameAncestorsInput.value = res.frame_ancestors

  if (!res.public_url && res.trusted_proxies.length === 0) {
    selectedPreset.value = 'direct'
  } else {
    let savedPresetId: string | null = null
    try {
      savedPresetId = localStorage.getItem(PROXY_PRESET_STORAGE_KEY)
    } catch {
      // ignore storage errors
    }
    const savedPreset = savedPresetId
      ? proxyPresets.value.find((p) => p.id === savedPresetId && p.cidrs === trustedProxiesInput.value)
      : undefined
    const matched =
      savedPreset ?? proxyPresets.value.find((p) => p.cidrs && p.cidrs === trustedProxiesInput.value)
    selectedPreset.value = matched ? matched.id : 'custom'
  }
}

async function load(isRefresh = false) {
  if (isRefresh) {
    refreshing.value = true
  } else {
    loading.value = true
  }
  error.value = null
  try {
    const [res, diagRes] = await Promise.all([
      apiFetch<GeneralSettings>('/api/v1/settings/general'),
      apiFetch<ProxyDiagnostics>('/api/v1/system/diagnostics').catch(() => null),
    ])
    data.value = res
    diag.value = diagRes
    if (!isRefresh || !isDirty.value) {
      syncFormFromData(res)
    }
  } catch (err) {
    error.value = formatApiError(err, 'settingsGeneral.loadFailed')
  } finally {
    loading.value = false
    refreshing.value = false
  }
}

onMounted(() => load(false))

function onPresetChange() {
  const preset = activePreset.value
  try {
    localStorage.setItem(PROXY_PRESET_STORAGE_KEY, preset.id)
  } catch {
    // ignore storage errors
  }
  if (preset.id === 'direct') {
    publicUrlInput.value = ''
    trustedProxiesInput.value = ''
  } else if (preset.id !== 'custom') {
    trustedProxiesInput.value = preset.cidrs
  }
}

function useCurrentBrowserUrl() {
  if (typeof window === 'undefined') return
  const base = getBasePath()
  publicUrlInput.value = `${window.location.origin}${base}`.replace(/\/+$/, '')
}

function addCurrentPeerIp() {
  if (!data.value?.observed_peer_ip) return
  const ip = data.value.observed_peer_ip
  const cidr = ip.includes(':') ? `${ip}/128` : `${ip}/32`
  const existing = trustedProxiesInput.value
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)
  if (!existing.includes(cidr) && !existing.includes(ip)) {
    existing.push(cidr)
    trustedProxiesInput.value = existing.join(',')
    selectedPreset.value = 'custom'
  }
}

function discardChanges() {
  if (!data.value) return
  syncFormFromData(data.value)
  error.value = null
}

async function copySnippet() {
  if (!activePreset.value.snippet) return
  const ok = await copyToClipboard(activePreset.value.snippet)
  if (ok) {
    copiedSnippet.value = true
    setTimeout(() => {
      copiedSnippet.value = false
    }, 2000)
  } else {
    error.value = t('settingsGeneral.copySnippetFailed')
  }
}

async function copyCallback(key: string, value: string) {
  const ok = await copyToClipboard(value)
  if (ok) {
    copiedCallbackKey.value = key
    setTimeout(() => {
      if (copiedCallbackKey.value === key) copiedCallbackKey.value = null
    }, 2000)
  } else {
    error.value = t('settingsGeneral.copySnippetFailed')
  }
}

async function saveGeneral() {
  error.value = null
  notice.value = null
  saving.value = true
  try {
    const res = await apiFetch<GeneralSettings>('/api/v1/settings/general', {
      method: 'PUT',
      body: JSON.stringify({
        public_url: publicUrlInput.value.trim() || null,
        trusted_proxies: trustedProxiesInput.value.trim(),
        frame_ancestors: frameAncestorsInput.value.trim() || "'none'",
      }),
    })
    data.value = res
    syncFormFromData(res)
    notice.value =
      res.base_path !== res.mounted_base_path
        ? t('settingsGeneral.savedRestartNotice')
        : t('settingsGeneral.savedImmediateNotice')
  } catch (err) {
    error.value = formatApiError(err, 'settingsGeneral.saveFailed')
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <div class="space-y-4">
    <!-- Loading / initial error states -->
    <div
      v-if="loading && !data"
      class="flex items-center gap-2 rounded-lg border bg-card p-6 text-sm text-muted-foreground"
    >
      <RefreshCw class="size-4 animate-spin" />
      {{ t('settingsGeneral.loading') }}
    </div>

    <div
      v-else-if="!data && error"
      class="flex flex-col gap-3 rounded-lg border border-destructive/40 bg-destructive/10 p-4 text-sm text-destructive sm:flex-row sm:items-center sm:justify-between"
    >
      <span>{{ error }}</span>
      <Button size="sm" variant="outline" class="h-10 sm:h-8 shrink-0" @click="load(false)">
        <RefreshCw class="size-3.5" />
        {{ t('settingsGeneral.retry') }}
      </Button>
    </div>

    <template v-if="data">
      <PageTabs v-model="activeTab" :tabs="tabs" :aria-label="t('settingsGeneral.tabsAria')" />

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

      <!-- Persistent Subpath Restart Banner -->
      <div
        v-if="restartRequiredForSubpath"
        class="flex items-start gap-3 rounded-lg border border-amber-500/40 bg-amber-500/10 p-4 text-sm text-amber-800 dark:text-amber-300"
      >
        <TriangleAlert class="mt-0.5 size-5 shrink-0" />
        <div>
          <p class="font-medium">{{ t('settingsGeneral.restartBannerTitle') }}</p>
          <p class="mt-1 text-xs text-amber-900/80 dark:text-amber-200/80">
            {{ t('settingsGeneral.restartBannerPrefix') }}
            <code class="font-mono">{{ data.mounted_base_path || '/' }}</code>{{ t('settingsGeneral.restartBannerMiddle') }}
            <code class="font-mono">{{ data.base_path || '/' }}</code>{{ t('settingsGeneral.restartBannerSuffix') }}
          </p>
        </div>
      </div>

      <!-- PostgreSQL Key Warning -->
      <div
        v-if="data.postgres_key_warning"
        class="flex items-start gap-3 rounded-lg border border-amber-500/40 bg-amber-500/10 p-4 text-sm text-amber-800 dark:text-amber-300"
      >
        <TriangleAlert class="mt-0.5 size-5 shrink-0" />
        <div class="min-w-0 flex-1">
          <p class="font-medium">{{ t('settingsGeneral.pgKeyWarningTitle') }}</p>
          <p class="mt-1 text-xs text-amber-900/80 dark:text-amber-200/80">
            {{ t('settingsGeneral.pgKeyWarningPrefix') }}
            <code class="font-mono">secret.key</code> {{ t('settingsGeneral.pgKeyWarningIn') }} <code class="break-all font-mono">{{ data.config_dir }}</code>.
            {{ t('settingsGeneral.pgKeyWarningSet') }} <code class="font-mono">MARQUEE_SECRET_KEY</code> {{ t('settingsGeneral.pgKeyWarningOr') }}
            <code class="font-mono">secret.key</code> {{ t('settingsGeneral.pgKeyWarningSuffix') }}
          </p>
        </div>
      </div>

      <!-- TAB 1: Proxy & URLs -->
      <Card v-if="activeTab === 'proxy'">
        <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-start sm:justify-between sm:p-6 space-y-0">
          <div class="min-w-0 space-y-1">
            <CardTitle class="flex flex-wrap items-center gap-2 text-base">
              <Globe class="size-4 shrink-0 text-muted-foreground" />
              {{ t('settingsGeneral.proxyCardTitle') }}
              <Badge
                v-if="isDirty"
                variant="outline"
                class="border-amber-500/40 text-[10px] text-amber-800 dark:text-amber-300"
              >
                {{ t('settingsGeneral.unsavedChanges') }}
              </Badge>
            </CardTitle>
            <CardDescription>
              {{ t('settingsGeneral.proxyCardDesc') }}
            </CardDescription>
          </div>

          <div class="flex flex-wrap items-center gap-2 rounded-md border bg-background/60 px-2.5 py-1.5 text-xs shrink-0">
            <span class="text-muted-foreground">{{ t('settingsGeneral.peerIpLabel') }}</span>
            <code class="break-all font-mono">{{ data.observed_peer_ip }}</code>
            <Badge
              :variant="data.matched_trusted_proxy ? 'secondary' : 'outline'"
              class="text-[10px]"
              :class="
                data.matched_trusted_proxy
                  ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400'
                  : 'text-muted-foreground'
              "
            >
              {{ data.matched_trusted_proxy ? t('settingsGeneral.trustedBadge') : t('settingsGeneral.directUntrustedBadge') }}
            </Badge>
            <Button
              v-if="!data.matched_trusted_proxy"
              type="button"
              size="sm"
              variant="outline"
              class="h-9 px-2.5 text-xs sm:h-7"
              @click="addCurrentPeerIp"
            >
              <Plus class="size-3" />
              {{ t('settingsGeneral.trustIp') }}
            </Button>
          </div>
        </CardHeader>

        <CardContent class="p-4 pt-0 sm:p-6 sm:pt-0">
          <form class="space-y-4" @submit.prevent="saveGeneral">
            <div class="space-y-1.5">
              <Label for="proxy-preset">{{ t('settingsGeneral.accessQuestionLabel') }}</Label>
              <select
                id="proxy-preset"
                v-model="selectedPreset"
                class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                @change="onPresetChange"
              >
                <option v-for="p in proxyPresets" :key="p.id" :value="p.id">
                  {{ p.label }}
                </option>
              </select>
            </div>

            <div class="flex items-start gap-2.5 rounded-lg border bg-muted/30 p-3 text-xs text-muted-foreground">
              <Info class="mt-0.5 size-4 shrink-0 text-foreground" />
              <div class="min-w-0 flex-1 space-y-2">
                <p>{{ activePreset.tip }}</p>
                <div v-if="activePreset.snippet" class="space-y-1.5">
                  <div class="flex items-center justify-between gap-2">
                    <span class="font-medium text-foreground">{{ t('settingsGeneral.recommendedSnippet') }}</span>
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      class="h-8 px-2 text-xs sm:h-7"
                      @click="copySnippet"
                    >
                      <Check v-if="copiedSnippet" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
                      <Copy v-else class="size-3.5" />
                      {{ copiedSnippet ? t('settingsGeneral.copied') : t('settingsGeneral.copy') }}
                    </Button>
                  </div>
                  <pre
                    class="overflow-x-auto rounded border bg-background p-2.5 font-mono text-[11px] text-foreground"
                  >{{ activePreset.snippet }}</pre>
                </div>
              </div>
            </div>

            <div class="space-y-1.5">
              <Label for="public-url">{{ t('settingsGeneral.publicUrlLabel') }}</Label>
              <div class="flex flex-col gap-2 sm:flex-row sm:items-center">
                <Input
                  id="public-url"
                  v-model="publicUrlInput"
                  placeholder="https://marquee.example.com"
                  class="min-w-0 flex-1 font-mono text-base sm:text-sm"
                />
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  class="h-10 shrink-0 sm:h-9"
                  @click="useCurrentBrowserUrl"
                >
                  <Link2 class="size-3.5" />
                  {{ t('settingsGeneral.useCurrentUrl') }}
                </Button>
              </div>
              <p class="text-xs text-muted-foreground">
                {{ t('settingsGeneral.publicUrlHintPrefix') }} <code class="font-mono">Secure</code> {{ t('settingsGeneral.publicUrlHintMiddle') }} <code class="font-mono">X-Forwarded-Proto: https</code> {{ t('settingsGeneral.publicUrlHintSuffix') }}
              </p>
            </div>

            <div class="space-y-1.5">
              <Label for="trusted-proxies">{{ t('settingsGeneral.trustedProxiesLabel') }}</Label>
              <Input
                id="trusted-proxies"
                v-model="trustedProxiesInput"
                placeholder="127.0.0.1/32,172.16.0.0/12,10.0.0.0/8,192.168.0.0/16"
                class="font-mono text-base sm:text-sm"
              />
              <p class="text-xs text-muted-foreground">
                {{ t('settingsGeneral.trustedProxiesHintPrefix') }} <code class="font-mono">X-Forwarded-*</code> {{ t('settingsGeneral.trustedProxiesHintMiddle') }} <code class="font-mono">0.0.0.0/0</code> {{ t('settingsGeneral.trustedProxiesHintSuffix') }}
              </p>
            </div>

            <div class="space-y-1.5">
              <Label for="frame-ancestors">{{ t('settingsGeneral.frameAncestorsLabel') }}</Label>
              <Input
                id="frame-ancestors"
                v-model="frameAncestorsInput"
                placeholder="'none'"
                class="font-mono text-base sm:text-sm"
              />
              <p class="text-xs text-muted-foreground">
                {{ t('settingsGeneral.frameAncestorsHintPrefix') }} <code class="font-mono">'none'</code> {{ t('settingsGeneral.frameAncestorsHintMiddle') }} <code class="font-mono">'self' https://home.example.com</code> {{ t('settingsGeneral.frameAncestorsHintHomarr') }} <code class="font-mono">*</code> {{ t('settingsGeneral.frameAncestorsHintSuffix') }}
              </p>
            </div>

            <div class="flex flex-wrap items-center gap-2 pt-1">
              <Button type="submit" size="sm" class="h-10 sm:h-8" :disabled="saving">
                <Save class="size-3.5" />
                {{ saving ? t('common.saving') : t('settingsGeneral.saveProxySettings') }}
              </Button>
              <Button
                v-if="isDirty"
                type="button"
                size="sm"
                variant="ghost"
                class="h-10 sm:h-8"
                :disabled="saving"
                @click="discardChanges"
              >
                <RotateCcw class="size-3.5" />
                {{ t('settingsGeneral.discard') }}
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>

      <!-- TAB 2: Proxy & Auth Diagnostics -->
      <div v-else-if="activeTab === 'diagnostics'" class="space-y-4">
        <Card>
          <CardHeader class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between sm:p-6 space-y-0">
            <div class="min-w-0 space-y-1">
              <CardTitle class="flex items-center gap-2 text-base">
                <Activity class="size-4 shrink-0 text-muted-foreground" />
                {{ t('settingsGeneral.diagnosticsTitle') }}
              </CardTitle>
              <CardDescription>
                {{ t('settingsGeneral.diagnosticsDesc') }}
              </CardDescription>
            </div>
            <Button
              type="button"
              size="sm"
              variant="outline"
              class="h-10 shrink-0 sm:h-8"
              :disabled="refreshing"
              @click="load(true)"
            >
              <RefreshCw class="size-3.5" :class="{ 'animate-spin': refreshing }" />
              {{ t('common.refresh') }}
            </Button>
          </CardHeader>

          <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
            <div
              v-for="(s, idx) in diag?.suggestions ?? []"
              :key="idx"
              class="rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-xs text-amber-800 dark:text-amber-300"
            >
              {{ s }}
            </div>

            <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
              <div class="rounded-lg border bg-background/50 p-3">
                <div class="text-xs text-muted-foreground">{{ t('settingsGeneral.tcpPeerIp') }}</div>
                <div class="mt-1 flex flex-wrap items-center gap-2">
                  <code class="break-all font-mono text-sm">{{ data.observed_peer_ip }}</code>
                  <Badge
                    :variant="data.matched_trusted_proxy ? 'secondary' : 'outline'"
                    class="text-[10px]"
                    :class="
                      data.matched_trusted_proxy
                        ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400'
                        : 'text-muted-foreground'
                    "
                  >
                    {{ data.matched_trusted_proxy ? t('settingsGeneral.trustedProxyBadge') : t('settingsGeneral.untrustedDirectBadge') }}
                  </Badge>
                </div>
              </div>

              <div class="rounded-lg border bg-background/50 p-3">
                <div class="text-xs text-muted-foreground">{{ t('settingsGeneral.resolvedClientIp') }}</div>
                <code class="mt-1 block break-all font-mono text-sm">{{ data.effective_client_ip }}</code>
              </div>

              <div class="rounded-lg border bg-background/50 p-3">
                <div class="text-xs text-muted-foreground">{{ t('settingsGeneral.effectiveOriginTls') }}</div>
                <div class="mt-1 flex flex-wrap items-center gap-2">
                  <code class="break-all font-mono text-sm">{{ data.effective_origin ?? '—' }}</code>
                  <Badge
                    :variant="data.is_https ? 'secondary' : 'outline'"
                    class="text-[10px]"
                    :class="
                      data.is_https
                        ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400'
                        : 'text-muted-foreground'
                    "
                  >
                    {{ data.is_https ? t('settingsGeneral.httpsSecureCookies') : t('settingsGeneral.httpBadge') }}
                  </Badge>
                </div>
              </div>
            </div>

            <div class="space-y-2 rounded-lg border bg-background/50 p-3">
              <div class="text-xs font-medium text-foreground">{{ t('settingsGeneral.observedHeadersTitle') }}</div>
              <div class="divide-y divide-border text-xs">
                <div
                  v-for="row in headerRows"
                  :key="row.name"
                  class="flex flex-col gap-1 py-2 first:pt-0 last:pb-0 sm:flex-row sm:items-center sm:justify-between sm:gap-4"
                >
                  <code class="shrink-0 font-mono text-muted-foreground">{{ row.name }}</code>
                  <code class="min-w-0 break-all font-mono text-foreground sm:text-right">
                    {{ row.value ?? '—' }}
                  </code>
                </div>
                <div
                  v-if="diag"
                  class="flex flex-col gap-1 py-2 last:pb-0 sm:flex-row sm:items-center sm:justify-between sm:gap-4"
                >
                  <span class="shrink-0 font-mono text-muted-foreground">{{ t('settingsSystem.forwardAuthHeadersLabel') }}</span>
                  <code class="min-w-0 break-all font-mono text-foreground sm:text-right">
                    {{
                      Object.keys(diag.detected_forward_auth_headers || {}).length > 0
                        ? Object.keys(diag.detected_forward_auth_headers).join(', ')
                        : t('settingsSystem.none')
                    }}
                  </code>
                </div>
              </div>
            </div>

            <div v-if="diag" class="space-y-2 text-xs">
              <div class="flex items-start justify-between gap-2 rounded-md border bg-background/50 px-3 py-2">
                <div class="min-w-0 flex-1">
                  <span class="text-muted-foreground">{{ t('settingsSystem.oidcCallbackLabel') }}</span>
                  <code class="break-all font-mono">{{ diag.oidc_callback_url }}</code>
                </div>
                <Button
                  type="button"
                  size="icon"
                  variant="ghost"
                  class="size-10 shrink-0 sm:size-8"
                  :aria-label="t('settingsSystem.copyOidcAria')"
                  @click="copyCallback('oidc', diag.oidc_callback_url)"
                >
                  <Check v-if="copiedCallbackKey === 'oidc'" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
                  <Copy v-else class="size-3.5" />
                </Button>
              </div>
              <div class="flex items-start justify-between gap-2 rounded-md border bg-background/50 px-3 py-2">
                <div class="min-w-0 flex-1">
                  <span class="text-muted-foreground">{{ t('settingsSystem.plexForwardLabel') }}</span>
                  <code class="break-all font-mono">{{ diag.plex_callback_url }}</code>
                </div>
                <Button
                  type="button"
                  size="icon"
                  variant="ghost"
                  class="size-10 shrink-0 sm:size-8"
                  :aria-label="t('settingsSystem.copyPlexAria')"
                  @click="copyCallback('plex', diag.plex_callback_url)"
                >
                  <Check v-if="copiedCallbackKey === 'plex'" class="size-3.5 text-emerald-600 dark:text-emerald-400" />
                  <Copy v-else class="size-3.5" />
                </Button>
              </div>
            </div>
          </CardContent>
        </Card>
      </div>
    </template>
  </div>
</template>

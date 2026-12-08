<script setup lang="ts">
import { ChevronDown, ChevronRight, Radio, RefreshCw, X } from 'lucide-vue-next'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'

const { t } = useI18n()

export interface IndexerModalItem {
  id: string
  name: string
  protocol: string
  base_url: string
  has_api_key: boolean
  categories: number[]
  enabled: boolean
  enable_rss?: boolean
  enable_interactive_search?: boolean
  enable_automatic_search?: boolean
  priority: number
  rate_limit_per_min: number
  minimum_seeders: number
  tags?: string[]
  download_client_id?: string | null
  api_path?: string
  additional_params?: string | null
  retention_days?: number | null
  allow_insecure_tls?: boolean
  seed_ratio_limit: number | null
  seed_time_limit_mins: number | null
  season_pack_seed_time_mins: number | null
  freeleech_mode: string
  skip_stalled_strikes: boolean
}

export interface IndexerDownloadClientOption {
  id: string
  name: string
  protocol: string
  enabled: boolean
}

interface CapsCategory {
  id: number
  name: string
}

type IndexerProtocol = 'newznab' | 'torznab' | 'torrent_rss'

interface IndexerPreset {
  id: string
  label: string
  protocol: IndexerProtocol
  group: 'usenet' | 'torrent'
  baseUrl: string
  categories: string
  apiPath?: string
  defaultApiKey?: string
}

const INDEXER_PRESETS: IndexerPreset[] = [
  { id: 'newznab', label: 'Newznab (Custom)', protocol: 'newznab', group: 'usenet', baseUrl: '', categories: '2000,5000' },
  { id: 'nzbgeek', label: 'NZBgeek', protocol: 'newznab', group: 'usenet', baseUrl: 'https://api.nzbgeek.info', categories: '2000,5000' },
  { id: 'drunkenslug', label: 'DrunkenSlug', protocol: 'newznab', group: 'usenet', baseUrl: 'https://api.drunkenslug.com', categories: '2000,5000' },
  { id: 'nzbfinder', label: 'NZBfinder', protocol: 'newznab', group: 'usenet', baseUrl: 'https://nzbfinder.ws', categories: '2000,5000' },
  { id: 'nzbplanet', label: 'NZBPlanet', protocol: 'newznab', group: 'usenet', baseUrl: 'https://api.nzbplanet.net', categories: '2000,5000' },
  { id: 'althub', label: 'AltHUB', protocol: 'newznab', group: 'usenet', baseUrl: 'https://api.althub.co.za', categories: '2000,5000' },
  { id: 'animetosho_newznab', label: 'AnimeTosho (Anime NZB)', protocol: 'newznab', group: 'usenet', baseUrl: 'https://feed.animetosho.org', categories: '5070', apiPath: '/api', defaultApiKey: '0' },
  { id: 'torznab', label: 'Torznab (Prowlarr / Jackett)', protocol: 'torznab', group: 'torrent', baseUrl: 'http://prowlarr:9696/1/api', categories: '2000,5000' },
  { id: 'animetosho_torznab', label: 'AnimeTosho (Anime Torrent)', protocol: 'torznab', group: 'torrent', baseUrl: 'https://feed.animetosho.org', categories: '5070', apiPath: '/api', defaultApiKey: '0' },
  { id: 'nyaa_prowlarr', label: 'Nyaa.si (Anime via Prowlarr)', protocol: 'torznab', group: 'torrent', baseUrl: 'http://prowlarr:9696', categories: '5070', apiPath: '/1/api' },
  { id: 'torrent_rss', label: 'Torrent RSS Feed', protocol: 'torrent_rss', group: 'torrent', baseUrl: '', categories: '' },
]

const usenetPresets = INDEXER_PRESETS.filter((p) => p.group === 'usenet')
const torrentPresets = INDEXER_PRESETS.filter((p) => p.group === 'torrent')

const props = withDefaults(
  defineProps<{
    open: boolean
    indexer?: IndexerModalItem | null
    downloadClients?: IndexerDownloadClientOption[]
    initialPresetId?: string
  }>(),
  {
    indexer: null,
    downloadClients: () => [],
    initialPresetId: 'newznab',
  },
)

const emit = defineEmits<{
  close: []
  saved: [message: string]
}>()

const selectedPresetId = ref<string>('newznab')
const catsExpanded = ref(false)
const rulesExpanded = ref(false)
const advancedExpanded = ref(false)
const discoveredCategories = ref<CapsCategory[]>([])
const fetchingCaps = ref(false)
const saving = ref(false)
const testing = ref(false)
const modalError = ref<string | null>(null)
const modalNotice = ref<string | null>(null)

const name = ref('')
const protocol = ref<IndexerProtocol>('newznab')
const baseUrl = ref('')
const apiKey = ref('')
const clearApiKey = ref(false)
const categoriesText = ref('2000,5000')
const enabled = ref(true)
const enableRss = ref(true)
const enableAutomaticSearch = ref(true)
const enableInteractiveSearch = ref(true)
const priority = ref(25)
const rateLimitPerMin = ref(30)
const tagsText = ref('')
const downloadClientId = ref('')
const apiPath = ref('/api')
const additionalParams = ref('')
const retentionDays = ref('')
const allowInsecureTls = ref(false)
const minSeeders = ref(1)
const seedRatioLimit = ref<string>('')
const seedTimeLimitMins = ref<string>('')
const seasonPackSeedTimeMins = ref<string>('')
const freeleechMode = ref<'none' | 'prefer' | 'only'>('none')
const skipStalledStrikes = ref(false)

const editingId = computed(() => props.indexer?.id ?? null)
const editingHasApiKey = computed(() => Boolean(props.indexer?.has_api_key))

const isTorrentProtocol = computed(
  () => protocol.value === 'torznab' || protocol.value === 'torrent_rss',
)
const isRssOnlyProtocol = computed(() => protocol.value === 'torrent_rss')
const compatibleDownloadClients = computed(() => {
  const targetProto = isTorrentProtocol.value ? 'torrent' : 'usenet'
  return props.downloadClients.filter((c) => c.protocol === targetProto)
})
const selectedCategoryIds = computed(() => parseCategories(categoriesText.value))
const modesSummary = computed(() => {
  const parts: string[] = []
  if (enableRss.value) parts.push(t('indexerModal.modeRss'))
  if (!isRssOnlyProtocol.value && enableAutomaticSearch.value) parts.push(t('indexerModal.modeAuto'))
  if (!isRssOnlyProtocol.value && enableInteractiveSearch.value) parts.push(t('indexerModal.modeInteractive'))
  return parts.length > 0 ? parts.join(' · ') : t('indexerModal.modeDisabled')
})
const rulesSummary = computed(() => {
  if (!isTorrentProtocol.value) {
    return retentionDays.value.trim()
      ? t('indexerModal.summaryMaxRetention', { days: retentionDays.value.trim() })
      : t('indexerModal.summaryUnlimitedRetention')
  }
  const parts = [t('indexerModal.summaryMinSeeders', { count: minSeeders.value || 0 })]
  if (freeleechMode.value === 'only') parts.push(t('indexerModal.summaryFreeleechOnly'))
  else if (freeleechMode.value === 'prefer') parts.push(t('indexerModal.summaryPreferFreeleech'))
  if (seedRatioLimit.value.trim()) parts.push(t('indexerModal.summaryRatio', { ratio: seedRatioLimit.value.trim() }))
  return parts.join(' · ')
})
const advancedSummary = computed(() => {
  const parts: string[] = []
  const overrideClient = props.downloadClients.find((c) => c.id === downloadClientId.value)
  parts.push(overrideClient ? overrideClient.name : t('indexerModal.summaryDefaultClient'))
  parts.push(t('indexerModal.summaryRateLimit', { count: rateLimitPerMin.value || 30 }))
  const tagCount = tagsText.value
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean).length
  if (tagCount > 0) parts.push(t('indexerModal.summaryTagCount', { count: tagCount }, tagCount))
  if (allowInsecureTls.value) parts.push(t('indexerModal.summarySelfSignedTls'))
  return parts.join(' · ')
})

function parseCategories(raw: string): number[] {
  return raw
    .split(',')
    .map((s) => Number.parseInt(s.trim(), 10))
    .filter((n) => Number.isFinite(n) && n > 0)
}

function selectPreset(preset: IndexerPreset) {
  if (editingId.value) return
  const prevWasTorrent = protocol.value !== 'newznab'
  const nextIsTorrent = preset.protocol !== 'newznab'
  selectedPresetId.value = preset.id
  protocol.value = preset.protocol
  if (prevWasTorrent !== nextIsTorrent) {
    downloadClientId.value = ''
  }
  name.value = preset.id === 'newznab' || preset.id === 'torznab' ? '' : preset.label
  baseUrl.value = preset.baseUrl
  categoriesText.value = preset.categories
  apiPath.value = preset.apiPath || '/api'
  if (preset.defaultApiKey !== undefined) {
    apiKey.value = preset.defaultApiKey
  }
  discoveredCategories.value = []
  if (preset.protocol === 'torrent_rss') {
    enableAutomaticSearch.value = false
    enableInteractiveSearch.value = false
  } else {
    enableAutomaticSearch.value = true
    enableInteractiveSearch.value = true
  }
}

function initForm() {
  clearApiKey.value = false
  catsExpanded.value = false
  rulesExpanded.value = false
  advancedExpanded.value = false
  discoveredCategories.value = []
  modalError.value = null
  modalNotice.value = null

  if (props.indexer) {
    const idx = props.indexer
    name.value = idx.name
    const p = idx.protocol.toLowerCase()
    protocol.value = p === 'torznab' ? 'torznab' : p === 'torrent_rss' ? 'torrent_rss' : 'newznab'
    baseUrl.value = idx.base_url
    apiKey.value = ''
    categoriesText.value = (idx.categories ?? []).join(',')
    enabled.value = idx.enabled
    enableRss.value = idx.enable_rss ?? true
    enableAutomaticSearch.value = idx.enable_automatic_search ?? true
    enableInteractiveSearch.value = idx.enable_interactive_search ?? true
    priority.value = idx.priority
    rateLimitPerMin.value = idx.rate_limit_per_min || 30
    tagsText.value = (idx.tags ?? []).join(', ')
    downloadClientId.value = idx.download_client_id ?? ''
    apiPath.value = idx.api_path || '/api'
    additionalParams.value = idx.additional_params ?? ''
    retentionDays.value = idx.retention_days != null ? String(idx.retention_days) : ''
    allowInsecureTls.value = Boolean(idx.allow_insecure_tls)
    minSeeders.value = idx.minimum_seeders
    seedRatioLimit.value = idx.seed_ratio_limit != null ? String(idx.seed_ratio_limit) : ''
    seedTimeLimitMins.value =
      idx.seed_time_limit_mins != null ? String(idx.seed_time_limit_mins) : ''
    seasonPackSeedTimeMins.value =
      idx.season_pack_seed_time_mins != null ? String(idx.season_pack_seed_time_mins) : ''
    freeleechMode.value =
      idx.freeleech_mode === 'prefer' || idx.freeleech_mode === 'only'
        ? idx.freeleech_mode
        : 'none'
    skipStalledStrikes.value = Boolean(idx.skip_stalled_strikes)
  } else {
    const preset =
      INDEXER_PRESETS.find((p) => p.id === props.initialPresetId) ?? INDEXER_PRESETS[0]!
    selectPreset(preset)
    apiKey.value = ''
    enabled.value = true
    enableRss.value = true
    priority.value = 25
    rateLimitPerMin.value = 30
    tagsText.value = ''
    downloadClientId.value = ''
    additionalParams.value = ''
    retentionDays.value = ''
    allowInsecureTls.value = false
    minSeeders.value = 1
    seedRatioLimit.value = ''
    seedTimeLimitMins.value = ''
    seasonPackSeedTimeMins.value = ''
    freeleechMode.value = 'none'
    skipStalledStrikes.value = false
  }
}

watch(
  () => [props.open, props.indexer?.id, props.initialPresetId],
  () => {
    if (props.open) initForm()
  },
  { immediate: true },
)

function closeModal() {
  if (saving.value) return
  emit('close')
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && props.open) {
    closeModal()
  }
}

onMounted(() => window.addEventListener('keydown', onKeydown))
onBeforeUnmount(() => window.removeEventListener('keydown', onKeydown))

function toggleDiscoveredCategory(id: number) {
  const cur = parseCategories(categoriesText.value)
  const next = cur.includes(id) ? cur.filter((c) => c !== id) : [...cur, id].sort((a, b) => a - b)
  categoriesText.value = next.join(',')
}

async function fetchCategoriesFromIndexer() {
  fetchingCaps.value = true
  modalError.value = null
  modalNotice.value = null
  try {
    const caps = await apiFetch<{ categories: CapsCategory[] }>('/api/v1/indexers/test', {
      method: 'POST',
      body: JSON.stringify({
        id: editingId.value || undefined,
        protocol: protocol.value,
        base_url: baseUrl.value.trim(),
        api_path: apiPath.value.trim() || '/api',
        api_key: clearApiKey.value ? '' : apiKey.value.trim() || null,
        allow_insecure_tls: allowInsecureTls.value,
      }),
    })
    discoveredCategories.value = caps.categories ?? []
    if (discoveredCategories.value.length > 0) {
      modalNotice.value = t('indexerModal.fetchedCategoriesNotice', { count: discoveredCategories.value.length })
    } else {
      modalNotice.value = t('indexerModal.noCategoriesNotice')
    }
  } catch (err) {
    modalError.value = formatApiError(err, 'indexerModal.fetchCategoriesFailed')
  } finally {
    fetchingCaps.value = false
  }
}

async function testFormConnection() {
  testing.value = true
  modalError.value = null
  modalNotice.value = null
  try {
    const caps = await apiFetch<{ server_title?: string | null; categories: CapsCategory[] }>(
      '/api/v1/indexers/test',
      {
        method: 'POST',
        body: JSON.stringify({
          id: editingId.value || undefined,
          protocol: protocol.value,
          base_url: baseUrl.value.trim(),
          api_path: apiPath.value.trim() || '/api',
          api_key: clearApiKey.value ? '' : apiKey.value.trim() || null,
          allow_insecure_tls: allowInsecureTls.value,
        }),
      },
    )
    if (caps.categories?.length) {
      discoveredCategories.value = caps.categories
    }
    modalNotice.value =
      protocol.value === 'torrent_rss'
        ? t('indexerModal.testRssOk', { detail: caps.server_title || t('indexerModal.rssFeedReachable') })
        : t('indexerModal.testCapsOk', { count: caps.categories.length })
  } catch (err) {
    modalError.value = formatApiError(err, 'indexerModal.testFailed')
  } finally {
    testing.value = false
  }
}

async function saveIndexer() {
  modalError.value = null
  modalNotice.value = null
  saving.value = true
  try {
    const isTorrent = isTorrentProtocol.value
    const parsedTags = tagsText.value
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)
    const parsedRetention =
      !isTorrent && retentionDays.value.trim() !== ''
        ? Number.parseInt(retentionDays.value, 10)
        : null
    const payload = {
      name: name.value.trim(),
      protocol: protocol.value,
      base_url: baseUrl.value.trim(),
      api_key: isRssOnlyProtocol.value ? null : clearApiKey.value ? '' : apiKey.value.trim() || null,
      categories: isRssOnlyProtocol.value ? [] : parseCategories(categoriesText.value),
      enabled: enabled.value,
      enable_rss: enableRss.value,
      enable_interactive_search: isRssOnlyProtocol.value ? false : enableInteractiveSearch.value,
      enable_automatic_search: isRssOnlyProtocol.value ? false : enableAutomaticSearch.value,
      priority: Number(priority.value) || 25,
      rate_limit_per_min: Math.max(1, Number(rateLimitPerMin.value) || 30),
      minimum_seeders: isTorrent ? Math.max(0, Number(minSeeders.value) || 0) : 0,
      tags: parsedTags,
      download_client_id: downloadClientId.value.trim() || null,
      api_path: isRssOnlyProtocol.value ? '/api' : apiPath.value.trim() || '/api',
      additional_params: isRssOnlyProtocol.value ? null : additionalParams.value.trim() || null,
      retention_days:
        parsedRetention !== null && Number.isFinite(parsedRetention) && parsedRetention > 0
          ? parsedRetention
          : null,
      allow_insecure_tls: allowInsecureTls.value,
      seed_ratio_limit:
        isTorrent && seedRatioLimit.value.trim() !== '' ? Number(seedRatioLimit.value) : null,
      seed_time_limit_mins:
        isTorrent && seedTimeLimitMins.value.trim() !== ''
          ? Number.parseInt(seedTimeLimitMins.value, 10)
          : null,
      season_pack_seed_time_mins:
        isTorrent && seasonPackSeedTimeMins.value.trim() !== ''
          ? Number.parseInt(seasonPackSeedTimeMins.value, 10)
          : null,
      freeleech_mode: isTorrent ? freeleechMode.value : 'none',
      skip_stalled_strikes: isTorrent ? skipStalledStrikes.value : false,
    }

    if (editingId.value) {
      await apiFetch(`/api/v1/indexers/${editingId.value}`, {
        method: 'PUT',
        body: JSON.stringify(payload),
      })
      emit('saved', t('indexerModal.updatedNotice', { name: payload.name }))
    } else {
      await apiFetch('/api/v1/indexers', {
        method: 'POST',
        body: JSON.stringify(payload),
      })
      emit('saved', t('indexerModal.addedNotice', { name: payload.name }))
    }
    emit('close')
  } catch (err) {
    modalError.value = formatApiError(err, 'indexerModal.saveFailed')
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <div
    v-if="open"
    role="dialog"
    aria-modal="true"
    :aria-label="editingId ? t('indexerModal.editTitle') : t('indexerModal.addTitle')"
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
  >
    <div class="flex max-h-[90dvh] w-full max-w-2xl flex-col rounded-lg border bg-card shadow-lg">
      <!-- Pinned Header -->
      <div class="flex items-center justify-between gap-2 border-b px-4 py-3 shrink-0">
        <div class="min-w-0">
          <h3 class="font-semibold truncate">
            {{ editingId ? t('indexerModal.editTitleNamed', { name: name || t('indexerModal.fallbackName') }) : t('indexerModal.addTitle') }}
          </h3>
          <p class="text-xs text-muted-foreground">
            {{ t('indexerModal.description') }}
          </p>
        </div>
        <Button size="icon" variant="ghost" :aria-label="t('indexerModal.closeAria')" @click="closeModal">
          <X class="size-4" />
        </Button>
      </div>

      <!-- Scrollable Body -->
      <div class="flex-1 min-h-0 overflow-y-auto p-4 space-y-5">
        <div
          v-if="modalError"
          class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive"
        >
          {{ modalError }}
        </div>
        <div
          v-if="modalNotice"
          class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-700 dark:text-emerald-400"
        >
          {{ modalNotice }}
        </div>

        <!-- Grouped Protocol & Preset Picker (Add) / Locked Protocol Badge (Edit) -->
        <div v-if="!editingId" class="space-y-3 rounded-lg border bg-muted/20 p-3">
          <div class="space-y-1.5">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              {{ t('indexerModal.usenetGroup') }}
            </div>
            <div class="flex flex-wrap gap-1.5">
              <Button
                v-for="preset in usenetPresets"
                :key="preset.id"
                type="button"
                size="sm"
                :variant="selectedPresetId === preset.id ? 'default' : 'outline'"
                @click="selectPreset(preset)"
              >
                {{ preset.label }}
              </Button>
            </div>
          </div>
          <div class="space-y-1.5 border-t pt-2.5">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              {{ t('indexerModal.torrentsGroup') }}
            </div>
            <div class="flex flex-wrap gap-1.5">
              <Button
                v-for="preset in torrentPresets"
                :key="preset.id"
                type="button"
                size="sm"
                :variant="selectedPresetId === preset.id ? 'default' : 'outline'"
                @click="selectPreset(preset)"
              >
                {{ preset.label }}
              </Button>
            </div>
          </div>
        </div>
        <div v-else class="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
          <span>{{ t('indexerModal.protocolLabel') }}</span>
          <Badge variant="secondary" class="text-xs uppercase">{{ protocol.replace('_', ' ') }}</Badge>
          <span class="text-[11px]">{{ t('indexerModal.lockedAfterCreation') }}</span>
        </div>

        <!-- ALWAYS VISIBLE: Core Connection & Priority -->
        <div class="space-y-4">
          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="idx-name">{{ t('indexerModal.name') }}</Label>
              <Input
                id="idx-name"
                v-model="name"
                class="text-base sm:text-sm"
                :placeholder="t('indexerModal.namePlaceholder')"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="idx-url">{{ isRssOnlyProtocol ? t('indexerModal.rssFeedUrl') : t('indexerModal.baseUrl') }}</Label>
              <Input
                id="idx-url"
                v-model="baseUrl"
                class="font-mono text-base sm:text-sm"
                :placeholder="
                  isRssOnlyProtocol
                    ? 'https://subsplease.org/rss/?t&r=1080'
                    : protocol === 'torznab'
                      ? 'http://prowlarr:9696/1/api'
                      : 'https://api.example.com'
                "
              />
            </div>
          </div>

          <div v-if="!isRssOnlyProtocol" class="space-y-1.5">
            <Label for="idx-key">{{ t('indexerModal.apiKey') }}</Label>
            <div class="flex items-center gap-2">
              <Input
                id="idx-key"
                v-model="apiKey"
                type="password"
                class="text-base sm:text-sm"
                :placeholder="
                  clearApiKey
                    ? t('indexerModal.apiKeyPlaceholderClear')
                    : editingHasApiKey
                      ? t('indexerModal.apiKeyPlaceholderKeep')
                      : t('indexerModal.apiKeyPlaceholderEncrypted')
                "
                @input="clearApiKey = false"
              />
              <Button
                v-if="editingId && editingHasApiKey"
                type="button"
                size="sm"
                :variant="clearApiKey ? 'destructive' : 'outline'"
                class="shrink-0"
                @click="
                  clearApiKey = !clearApiKey;
                  if (clearApiKey) apiKey = ''
                "
              >
                {{ clearApiKey ? t('indexerModal.undoClear') : t('indexerModal.clear') }}
              </Button>
            </div>
          </div>

          <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 items-end">
            <div class="space-y-1.5">
              <Label for="idx-priority">{{ t('indexerModal.priority') }}</Label>
              <Input
                id="idx-priority"
                v-model.number="priority"
                type="number"
                min="1"
                max="50"
                class="text-base sm:text-sm"
              />
            </div>
            <label class="flex cursor-pointer items-center justify-between gap-2.5 rounded-md border px-3 py-2 text-sm">
              <span class="text-xs font-medium">{{ t('indexerModal.indexerEnabled') }}</span>
              <input v-model="enabled" type="checkbox" class="size-4 accent-primary" />
            </label>
          </div>
        </div>

        <!-- EXPANDABLE BOX 1: Categories & Search Modes -->
        <div class="rounded-lg border bg-muted/15 overflow-hidden">
          <button
            type="button"
            class="flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left hover:bg-muted/40 transition-colors cursor-pointer"
            @click="catsExpanded = !catsExpanded"
          >
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                <span class="text-xs font-semibold">{{ t('indexerModal.categoriesAndModes') }}</span>
                <Badge variant="outline" class="font-mono text-[10px] font-normal">
                  {{ isRssOnlyProtocol ? t('indexerModal.directRss') : categoriesText.trim() || t('indexerModal.allCategories') }}
                </Badge>
                <Badge variant="secondary" class="text-[10px]">
                  {{ modesSummary }}
                </Badge>
              </div>
              <p class="mt-0.5 text-[11px] text-muted-foreground">
                {{ t('indexerModal.categoriesDescription') }}
              </p>
            </div>
            <ChevronDown v-if="catsExpanded" class="size-4 shrink-0 text-muted-foreground" />
            <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
          </button>

          <div v-if="catsExpanded" class="space-y-4 border-t p-3.5">
            <div v-if="!isRssOnlyProtocol" class="space-y-2">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <Label for="idx-cats" class="text-xs">{{ t('indexerModal.categoriesLabel') }}</Label>
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  class="h-7 text-xs"
                  :disabled="fetchingCaps || !baseUrl.trim()"
                  @click="fetchCategoriesFromIndexer"
                >
                  <RefreshCw class="mr-1.5 size-3" :class="{ 'animate-spin': fetchingCaps }" />
                  {{ fetchingCaps ? t('indexerModal.fetching') : t('indexerModal.fetchCategories') }}
                </Button>
              </div>
              <Input
                id="idx-cats"
                v-model="categoriesText"
                class="font-mono text-base sm:text-xs"
                placeholder="2000,5000"
              />
              <div v-if="discoveredCategories.length > 0" class="flex flex-wrap gap-1.5 pt-1">
                <button
                  v-for="cat in discoveredCategories"
                  :key="cat.id"
                  type="button"
                  class="rounded-md border px-2 py-1 text-xs transition-colors cursor-pointer"
                  :class="
                    selectedCategoryIds.includes(cat.id)
                      ? 'border-primary bg-primary text-primary-foreground font-medium'
                      : 'border-border bg-background text-muted-foreground hover:text-foreground'
                  "
                  @click="toggleDiscoveredCategory(cat.id)"
                >
                  {{ cat.id }} · {{ cat.name }}
                </button>
              </div>
            </div>

            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3 border-t pt-3">
              <label class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2 text-xs">
                <input v-model="enableRss" type="checkbox" class="size-4 accent-primary" />
                <span>{{ t('indexerModal.enableRssSync') }}</span>
              </label>
              <label
                v-if="!isRssOnlyProtocol"
                class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2 text-xs"
              >
                <input v-model="enableAutomaticSearch" type="checkbox" class="size-4 accent-primary" />
                <span>{{ t('indexerModal.enableAutomaticSearch') }}</span>
              </label>
              <label
                v-if="!isRssOnlyProtocol"
                class="flex cursor-pointer items-center gap-2 rounded-md border bg-background px-3 py-2 text-xs"
              >
                <input v-model="enableInteractiveSearch" type="checkbox" class="size-4 accent-primary" />
                <span>{{ t('indexerModal.enableInteractiveSearch') }}</span>
              </label>
            </div>
          </div>
        </div>

        <!-- EXPANDABLE BOX 2: Tracker Rules / Retention -->
        <div class="rounded-lg border bg-muted/15 overflow-hidden">
          <button
            type="button"
            class="flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left hover:bg-muted/40 transition-colors cursor-pointer"
            @click="rulesExpanded = !rulesExpanded"
          >
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                <span class="text-xs font-semibold">
                  {{ isTorrentProtocol ? t('indexerModal.torrentRulesTitle') : t('indexerModal.usenetRetentionTitle') }}
                </span>
                <Badge variant="outline" class="text-[10px] font-normal">
                  {{ rulesSummary }}
                </Badge>
              </div>
              <p class="mt-0.5 text-[11px] text-muted-foreground">
                {{
                  isTorrentProtocol
                    ? t('indexerModal.torrentRulesDescription')
                    : t('indexerModal.usenetRetentionDescription')
                }}
              </p>
            </div>
            <ChevronDown v-if="rulesExpanded" class="size-4 shrink-0 text-muted-foreground" />
            <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
          </button>

          <div v-if="rulesExpanded" class="space-y-4 border-t p-3.5">
            <template v-if="isTorrentProtocol">
              <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
                <div class="space-y-1.5">
                  <Label for="idx-seeders">{{ t('indexerModal.minSeeders') }}</Label>
                  <Input
                    id="idx-seeders"
                    v-model.number="minSeeders"
                    type="number"
                    min="0"
                    class="text-base sm:text-sm"
                  />
                </div>
                <div class="space-y-1.5">
                  <Label for="idx-fl">{{ t('indexerModal.freeleechMode') }}</Label>
                  <select
                    id="idx-fl"
                    v-model="freeleechMode"
                    class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                  >
                    <option value="none">{{ t('indexerModal.freeleechNone') }}</option>
                    <option value="prefer">{{ t('indexerModal.freeleechPrefer') }}</option>
                    <option value="only">{{ t('indexerModal.freeleechOnly') }}</option>
                  </select>
                </div>
                <div class="space-y-1.5">
                  <Label for="idx-ratio">{{ t('indexerModal.seedRatioLimit') }}</Label>
                  <Input
                    id="idx-ratio"
                    v-model="seedRatioLimit"
                    type="number"
                    step="0.1"
                    min="0"
                    class="text-base sm:text-sm"
                    :placeholder="t('indexerModal.seedRatioPlaceholder')"
                  />
                </div>
                <div class="space-y-1.5">
                  <Label for="idx-seed-time">{{ t('indexerModal.seedTimeLimit') }}</Label>
                  <Input
                    id="idx-seed-time"
                    v-model="seedTimeLimitMins"
                    type="number"
                    min="0"
                    class="text-base sm:text-sm"
                    :placeholder="t('indexerModal.seedTimePlaceholder')"
                  />
                </div>
                <div class="space-y-1.5 sm:col-span-2">
                  <Label for="idx-pack-time">{{ t('indexerModal.seasonPackSeedTime') }}</Label>
                  <Input
                    id="idx-pack-time"
                    v-model="seasonPackSeedTimeMins"
                    type="number"
                    min="0"
                    class="text-base sm:text-sm"
                    :placeholder="t('indexerModal.seasonPackSeedTimePlaceholder')"
                  />
                </div>
              </div>
              <label class="flex cursor-pointer items-start gap-2.5 rounded-md border bg-background px-3 py-2.5 text-xs">
                <input v-model="skipStalledStrikes" type="checkbox" class="mt-0.5 size-4 accent-primary shrink-0" />
                <span>
                  {{ t('indexerModal.skipStalledStrikes') }}
                </span>
              </label>
            </template>
            <template v-else>
              <div class="space-y-1.5 sm:max-w-xs">
                <Label for="idx-retention">{{ t('indexerModal.maxRetentionLabel') }}</Label>
                <Input
                  id="idx-retention"
                  v-model="retentionDays"
                  type="number"
                  min="0"
                  class="text-base sm:text-sm"
                  :placeholder="t('indexerModal.maxRetentionPlaceholder')"
                />
              </div>
              <p class="text-xs text-muted-foreground">
                {{ t('indexerModal.maxRetentionHint') }}
              </p>
            </template>
          </div>
        </div>

        <!-- EXPANDABLE BOX 3: Routing & Advanced -->
        <div class="rounded-lg border bg-muted/15 overflow-hidden">
          <button
            type="button"
            class="flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left hover:bg-muted/40 transition-colors cursor-pointer"
            @click="advancedExpanded = !advancedExpanded"
          >
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                <span class="text-xs font-semibold">{{ t('indexerModal.routingAndAdvanced') }}</span>
                <Badge variant="outline" class="text-[10px] font-normal">
                  {{ advancedSummary }}
                </Badge>
              </div>
              <p class="mt-0.5 text-[11px] text-muted-foreground">
                {{ t('indexerModal.routingDescription') }}
              </p>
            </div>
            <ChevronDown v-if="advancedExpanded" class="size-4 shrink-0 text-muted-foreground" />
            <ChevronRight v-else class="size-4 shrink-0 text-muted-foreground" />
          </button>

          <div v-if="advancedExpanded" class="space-y-4 border-t p-3.5">
            <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div class="space-y-1.5">
                <Label for="idx-dlclient">{{ t('indexerModal.downloadClientOverride') }}</Label>
                <select
                  id="idx-dlclient"
                  v-model="downloadClientId"
                  class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm"
                >
                  <option value="">{{ t('indexerModal.anyEnabledClient') }}</option>
                  <option v-for="c in compatibleDownloadClients" :key="c.id" :value="c.id">
                    {{ c.name }}{{ c.enabled ? '' : ` ${t('indexerModal.disabledSuffix')}` }}
                  </option>
                </select>
              </div>
              <div class="space-y-1.5">
                <Label for="idx-ratelimit">{{ t('indexerModal.rateLimitLabel') }}</Label>
                <Input
                  id="idx-ratelimit"
                  v-model.number="rateLimitPerMin"
                  type="number"
                  min="1"
                  max="300"
                  class="text-base sm:text-sm"
                />
              </div>
              <div class="space-y-1.5 sm:col-span-2">
                <Label for="idx-tags">{{ t('indexerModal.tagsLabel') }}</Label>
                <Input
                  id="idx-tags"
                  v-model="tagsText"
                  class="text-base sm:text-sm"
                  :placeholder="t('indexerModal.tagsPlaceholder')"
                />
              </div>
              <div v-if="!isRssOnlyProtocol" class="space-y-1.5">
                <Label for="idx-apipath">{{ t('indexerModal.apiPath') }}</Label>
                <Input
                  id="idx-apipath"
                  v-model="apiPath"
                  class="font-mono text-base sm:text-sm"
                  placeholder="/api"
                />
              </div>
              <div v-if="!isRssOnlyProtocol" class="space-y-1.5">
                <Label for="idx-params">{{ t('indexerModal.additionalParams') }}</Label>
                <Input
                  id="idx-params"
                  v-model="additionalParams"
                  class="font-mono text-base sm:text-sm"
                  :placeholder="t('indexerModal.additionalParamsPlaceholder')"
                />
              </div>
            </div>
            <label class="flex cursor-pointer items-center gap-2.5 rounded-md border bg-background px-3 py-2 text-xs">
              <input v-model="allowInsecureTls" type="checkbox" class="size-4 accent-primary" />
              <span>{{ t('indexerModal.allowSelfSignedTls') }}</span>
            </label>
          </div>
        </div>
      </div>

      <!-- Pinned Footer -->
      <div class="flex flex-wrap items-center justify-between gap-2 border-t px-4 py-3 shrink-0">
        <Button
          size="sm"
          variant="outline"
          class="min-h-10 sm:min-h-9"
          :disabled="testing || !baseUrl.trim()"
          @click="testFormConnection"
        >
          <Radio class="mr-1.5 size-3.5" />
          {{ testing ? t('indexerModal.testing') : t('indexerModal.testConnection') }}
        </Button>
        <div class="flex items-center gap-2">
          <Button size="sm" variant="outline" class="min-h-10 sm:min-h-9" @click="closeModal">
            {{ t('common.cancel') }}
          </Button>
          <Button
            size="sm"
            class="min-h-10 sm:min-h-9"
            :disabled="saving || !name.trim() || !baseUrl.trim()"
            @click="saveIndexer"
          >
            {{ saving ? t('common.saving') : editingId ? t('common.saveChanges') : t('indexerModal.saveIndexer') }}
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>

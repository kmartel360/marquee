<script setup lang="ts">
import { HardDrive, Layers, ListFilter, RefreshCw, SlidersHorizontal, Sparkles } from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import CommunitySyncTab from '@/components/quality/CommunitySyncTab.vue'
import FileSizeLimitsTab from '@/components/quality/FileSizeLimitsTab.vue'
import QualityProfilesTab from '@/components/quality/QualityProfilesTab.vue'
import SavedProfilesTab from '@/components/quality/SavedProfilesTab.vue'
import { Button } from '@/components/ui/button'
import { ApiError, apiFetch } from '@/lib/api'
import type {
  CustomFormat,
  GlobalSizeLimits,
  QualityProfile,
  SyncSource,
} from '@/lib/quality'

type QualityTabId = 'simple' | 'advanced' | 'saved' | 'sizes' | 'sync'

const activeTab = ref<QualityTabId>('simple')
const focusProfileId = ref<string | null>(null)

const profiles = ref<QualityProfile[]>([])
const formats = ref<CustomFormat[]>([])
const syncSources = ref<SyncSource[]>([])
const sizeLimits = ref<GlobalSizeLimits>({ preset: 'trash', tiers: [] })
const loading = ref(false)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

const simpleCount = computed(() => profiles.value.filter((p) => p.simple_config?.enabled).length)
const advancedCount = computed(() => profiles.value.filter((p) => !p.simple_config?.enabled).length)

const qualityTabs = computed<PageTabItem<QualityTabId>[]>(() => [
  { id: 'simple', label: 'Simple', icon: SlidersHorizontal, count: simpleCount.value },
  { id: 'advanced', label: 'TRaSH / Profilarr', icon: Layers, count: advancedCount.value },
  { id: 'saved', label: 'Saved Profiles', icon: ListFilter, count: profiles.value.length },
  { id: 'sizes', label: 'File Size', icon: HardDrive },
  { id: 'sync', label: 'Sync', icon: Sparkles },
])

const activeTabMeta = computed(() => {
  switch (activeTab.value) {
    case 'simple':
      return {
        title: 'Simple Lifecycle Profiles',
        description:
          'Plain-English movie and TV upgrade timelines, codec/language rules, and auto-updating bad-group protection.',
      }
    case 'advanced':
      return {
        title: 'TRaSH / Profilarr Profiles',
        description:
          'Granular Custom Format point scoring and tier controls synced from TRaSH Guides or Profilarr.',
      }
    case 'saved':
      return {
        title: 'Saved Profiles',
        description:
          'All Simple, Built-in, TRaSH, and Profilarr profiles currently saved on this server.',
      }
    case 'sizes':
      return {
        title: 'File Size Limits',
        description:
          'Configure minimum, preferred, and maximum GB/hr limits per quality tier across your library.',
      }
    case 'sync':
      return {
        title: 'Sync & Profilarr',
        description:
          'Connect external Profilarr or sync TRaSH Guides community profiles and custom formats.',
      }
  }
})

function showNotice(msg: string) {
  error.value = null
  notice.value = msg
}

function showError(msg: string) {
  notice.value = null
  error.value = msg
}

function openProfileInTab(p: QualityProfile) {
  focusProfileId.value = p.id
  activeTab.value = p.simple_config?.enabled ? 'simple' : 'advanced'
}

async function loadAll() {
  loading.value = true
  error.value = null
  try {
    const [p, f, s, lim] = await Promise.all([
      apiFetch<QualityProfile[]>('/api/v1/quality/profiles'),
      apiFetch<CustomFormat[]>('/api/v1/quality/formats'),
      apiFetch<SyncSource[]>('/api/v1/quality/sync/sources'),
      apiFetch<GlobalSizeLimits>('/api/v1/quality/size-limits'),
    ])
    profiles.value = p
    formats.value = f
    syncSources.value = s
    sizeLimits.value = lim
  } catch (err) {
    error.value = err instanceof ApiError ? err.message : 'Failed to load quality configuration'
  } finally {
    loading.value = false
  }
}

onMounted(loadAll)
</script>

<template>
  <div class="space-y-6">
    <!-- Clean 5-Tab Top Navigation -->
    <PageTabs
      v-model="activeTab"
      :tabs="qualityTabs"
      aria-label="Quality settings sections"
    >
      <template #actions>
        <Button size="sm" variant="outline" :disabled="loading" @click="loadAll">
          <RefreshCw class="mr-1.5 h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
          Refresh
        </Button>
      </template>
    </PageTabs>

    <!-- Status Banners -->
    <div
      v-if="error"
      role="alert"
      class="rounded-lg border border-destructive/40 bg-destructive/10 px-4 py-2.5 text-sm text-destructive"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      role="status"
      class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-700 dark:text-emerald-400"
    >
      {{ notice }}
    </div>

    <!-- Active Tab Heading -->
    <div>
      <h2 class="text-base font-semibold tracking-tight">{{ activeTabMeta.title }}</h2>
      <p class="text-xs text-muted-foreground">
        {{ activeTabMeta.description }}
      </p>
    </div>

    <QualityProfilesTab
      v-if="activeTab === 'simple'"
      mode="simple"
      :profiles="profiles"
      :formats="formats"
      :size-limits="sizeLimits"
      :initial-profile-id="focusProfileId"
      @reload="loadAll"
      @open-catalog="activeTab = 'sync'"
      @notify="showNotice"
      @error="showError"
    />

    <QualityProfilesTab
      v-else-if="activeTab === 'advanced'"
      mode="advanced"
      :profiles="profiles"
      :formats="formats"
      :size-limits="sizeLimits"
      :initial-profile-id="focusProfileId"
      @reload="loadAll"
      @open-catalog="activeTab = 'sync'"
      @notify="showNotice"
      @error="showError"
    />

    <SavedProfilesTab
      v-else-if="activeTab === 'saved'"
      :profiles="profiles"
      @edit="openProfileInTab"
      @reload="loadAll"
      @notify="showNotice"
      @error="showError"
    />

    <FileSizeLimitsTab
      v-else-if="activeTab === 'sizes'"
      :size-limits="sizeLimits"
      @updated="sizeLimits = $event"
      @notify="showNotice"
      @error="showError"
    />

    <CommunitySyncTab
      v-else
      :sync-sources="syncSources"
      @reload="loadAll"
      @notify="showNotice"
      @error="showError"
    />
  </div>
</template>

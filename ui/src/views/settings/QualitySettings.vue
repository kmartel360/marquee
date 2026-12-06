<script setup lang="ts">
import { HardDrive, RefreshCw, SlidersHorizontal, Sparkles } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import CommunitySyncTab from '@/components/quality/CommunitySyncTab.vue'
import FileSizeLimitsTab from '@/components/quality/FileSizeLimitsTab.vue'
import QualityProfilesTab from '@/components/quality/QualityProfilesTab.vue'
import { Button } from '@/components/ui/button'
import { ApiError, apiFetch } from '@/lib/api'
import type {
  CustomFormat,
  GlobalSizeLimits,
  QualityProfile,
  SyncSource,
} from '@/lib/quality'

const activeTab = ref<'profiles' | 'sizes' | 'sync'>('profiles')
const profiles = ref<QualityProfile[]>([])
const formats = ref<CustomFormat[]>([])
const syncSources = ref<SyncSource[]>([])
const sizeLimits = ref<GlobalSizeLimits>({ preset: 'trash', tiers: [] })
const loading = ref(false)
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

function showNotice(msg: string) {
  error.value = null
  notice.value = msg
}

function showError(msg: string) {
  notice.value = null
  error.value = msg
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
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="text-2xl font-semibold tracking-tight">Quality &amp; Profiles</h2>
        <p class="text-sm text-muted-foreground">
          Powered 1-to-1 by TRaSH Guides &amp; Profilarr—with plain-English rules, live release previews, and human file size limits.
        </p>
      </div>
      <Button size="sm" variant="outline" :disabled="loading" @click="loadAll">
        <RefreshCw class="mr-1.5 h-3.5 w-3.5" :class="{ 'animate-spin': loading }" />
        Refresh
      </Button>
    </div>

    <!-- Status Banners -->
    <div
      v-if="error"
      class="rounded-lg border border-destructive/40 bg-destructive/10 px-4 py-2.5 text-sm text-destructive"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      class="rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-4 py-2.5 text-sm text-emerald-400"
    >
      {{ notice }}
    </div>

    <!-- Clean 3-Tab Navigation -->
    <div class="flex flex-wrap gap-2 border-b border-border pb-3">
      <Button
        size="sm"
        :variant="activeTab === 'profiles' ? 'default' : 'ghost'"
        @click="activeTab = 'profiles'"
      >
        <SlidersHorizontal class="mr-1.5 h-4 w-4" />
        Quality Profiles ({{ profiles.length }})
      </Button>
      <Button
        size="sm"
        :variant="activeTab === 'sizes' ? 'default' : 'ghost'"
        @click="activeTab = 'sizes'"
      >
        <HardDrive class="mr-1.5 h-4 w-4" />
        File Size Limits
      </Button>
      <Button
        size="sm"
        :variant="activeTab === 'sync' ? 'default' : 'ghost'"
        @click="activeTab = 'sync'"
      >
        <Sparkles class="mr-1.5 h-4 w-4" />
        Sync &amp; Profilarr
      </Button>
    </div>

    <QualityProfilesTab
      v-if="activeTab === 'profiles'"
      :profiles="profiles"
      :formats="formats"
      :size-limits="sizeLimits"
      @reload="loadAll"
      @open-catalog="activeTab = 'sync'"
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

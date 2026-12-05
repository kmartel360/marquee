<script setup lang="ts">
import { Film, FolderPlus, RefreshCw, Search } from 'lucide-vue-next'
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import AppShell from '@/components/AppShell.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { ApiError, apiFetch } from '@/lib/api'

interface MediaFile {
  id: string
  resolution: string | null
  hdr_format: string | null
}

interface VersionTarget {
  id: string
  library_id: string
  label: string
  files: MediaFile[]
}

interface MediaItem {
  id: string
  media_type: string
  title: string
  year: number | null
  poster_url: string | null
  versions: VersionTarget[]
}

const route = useRoute()
const items = ref<MediaItem[]>([])
const search = ref('')
const loading = ref(false)
const scanning = ref(false)
const error = ref<string | null>(null)

const activeLibraryId = computed(() =>
  typeof route.params.libraryId === 'string' ? route.params.libraryId : '',
)

async function loadItems() {
  loading.value = true
  error.value = null
  try {
    const params = new URLSearchParams()
    if (activeLibraryId.value) params.set('library_id', activeLibraryId.value)
    if (search.value.trim()) params.set('q', search.value.trim())
    const qs = params.toString()
    items.value = await apiFetch<MediaItem[]>(`/api/v1/library/items${qs ? `?${qs}` : ''}`)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load library'
  } finally {
    loading.value = false
  }
}

async function scanNow() {
  scanning.value = true
  error.value = null
  try {
    const path = activeLibraryId.value
      ? `/api/v1/libraries/${activeLibraryId.value}/scan`
      : '/api/v1/libraries/scan-all'
    await apiFetch(path, { method: 'POST' })
    await loadItems()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Library scan failed'
  } finally {
    scanning.value = false
  }
}

onMounted(loadItems)
watch(activeLibraryId, loadItems)
</script>

<template>
  <AppShell :title="activeLibraryId ? 'Library' : 'All Media'">
    <div class="mx-auto max-w-6xl space-y-6">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="relative w-full max-w-sm">
          <Search class="pointer-events-none absolute left-3 top-2.5 size-4 text-muted-foreground" />
          <Input
            v-model="search"
            placeholder="Filter titles…"
            class="pl-9"
            @keyup.enter="loadItems"
          />
        </div>
        <div class="flex gap-2">
          <Button size="sm" variant="outline" :disabled="scanning" @click="scanNow">
            <RefreshCw class="size-3.5" :class="{ 'animate-spin': scanning }" />
            {{ scanning ? 'Scanning…' : 'Scan Library' }}
          </Button>
          <Button as="a" href="#/settings/libraries" size="sm" variant="outline" class="hidden" />
          <RouterLink to="/settings/libraries">
            <Button size="sm" variant="secondary">
              <FolderPlus class="size-3.5" />
              Manage Libraries
            </Button>
          </RouterLink>
        </div>
      </div>

      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
      >
        {{ error }}
      </div>

      <div
        v-if="!loading && items.length === 0"
        class="flex min-h-[50vh] flex-col items-center justify-center rounded-xl border border-dashed p-10 text-center"
      >
        <Film class="size-10 text-muted-foreground/60" />
        <h2 class="mt-3 text-base font-medium">No media items indexed yet</h2>
        <p class="mt-1 max-w-sm text-sm text-muted-foreground">
          Add your Movies, TV, or Anime root folders in Settings → Libraries and run a read-only scan.
        </p>
        <RouterLink to="/settings/libraries" class="mt-4">
          <Button size="sm">Configure Libraries</Button>
        </RouterLink>
      </div>

      <div v-else class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5">
        <RouterLink
          v-for="item in items"
          :key="item.id"
          :to="`/media/${item.id}`"
          class="group overflow-hidden rounded-xl border bg-card transition-colors hover:border-primary/50"
        >
          <div class="relative aspect-[2/3] w-full bg-muted">
            <img
              v-if="item.poster_url"
              :src="item.poster_url"
              :alt="item.title"
              class="h-full w-full object-cover transition-transform duration-300 group-hover:scale-105"
              loading="lazy"
            />
            <div v-else class="flex h-full items-center justify-center p-4 text-center text-xs text-muted-foreground">
              {{ item.title }}
            </div>
            <div class="absolute right-2 top-2 flex flex-col items-end gap-1">
              <Badge
                v-for="v in item.versions"
                :key="v.id"
                variant="secondary"
                class="bg-background/85 text-[10px] backdrop-blur-xs"
              >
                {{ v.label }}
              </Badge>
            </div>
          </div>
          <div class="p-3">
            <p class="truncate text-sm font-medium">{{ item.title }}</p>
            <div class="mt-1 flex items-center justify-between text-xs text-muted-foreground">
              <span>{{ item.year || '—' }}</span>
              <span class="uppercase">{{ item.media_type }}</span>
            </div>
          </div>
        </RouterLink>
      </div>
    </div>
  </AppShell>
</template>

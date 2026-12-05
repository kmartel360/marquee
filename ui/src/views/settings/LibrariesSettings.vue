<script setup lang="ts">
import { CircleCheck, FolderPlus, KeyRound, Play, Plus, Trash2 } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import FolderBrowser from '@/components/FolderBrowser.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'
import {
  MINIMUM_AVAILABILITY_OPTIONS,
  MONITOR_PRESET_OPTIONS,
  type QualityProfileOption,
} from '@/lib/search'

interface RootFolderItem {
  id: string
  path: string
  health: { exists: boolean; readable: boolean; writable: boolean; device_id: number | null }
}

interface LibraryItem {
  id: string
  name: string
  media_type: string
  default_tier: string
  default_quality_profile_id: string | null
  default_quality_profile_name: string | null
  default_monitor_preset: string
  default_minimum_availability: string
  default_use_season_folders: boolean
  root_folders: RootFolderItem[]
}

const libraries = ref<LibraryItem[]>([])
const profiles = ref<QualityProfileOption[]>([])
const tmdbConfigured = ref(false)
const tmdbKey = ref('')
const libName = ref('Movies')
const libType = ref('movies')
const libTier = ref('1080p')
const libProfileId = ref('')
const libMonitorPreset = ref('all')
const libMinAvailability = ref('released')
const libUseSeasonFolders = ref(true)
const libPath = ref('')
const showBrowser = ref(false)
const scanningId = ref<string | null>(null)
const notice = ref<string | null>(null)
const error = ref<string | null>(null)

async function load() {
  error.value = null
  try {
    const [libs, meta, profs] = await Promise.all([
      apiFetch<LibraryItem[]>('/api/v1/libraries'),
      apiFetch<{ tmdb_configured: boolean }>('/api/v1/settings/metadata'),
      apiFetch<QualityProfileOption[]>('/api/v1/quality/profiles'),
    ])
    libraries.value = libs
    tmdbConfigured.value = meta.tmdb_configured
    profiles.value = profs
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load libraries'
  }
}

async function updateLibraryDefaultProfile(lib: LibraryItem, profileId: string) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/libraries/${lib.id}`, {
      method: 'PATCH',
      body: JSON.stringify({ default_quality_profile_id: profileId }),
    })
    notice.value = `Updated default quality profile for '${lib.name}'`
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to update library'
  }
}

onMounted(load)

async function saveTmdb() {
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/settings/metadata', {
      method: 'PUT',
      body: JSON.stringify({ tmdb_api_key: tmdbKey.value }),
    })
    tmdbKey.value = ''
    notice.value = 'TMDB API key saved (encrypted at rest)'
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to save TMDB key'
  }
}

async function testTmdb() {
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/settings/metadata/tmdb/test', {
      method: 'POST',
      body: JSON.stringify({ api_key: tmdbKey.value }),
    })
    notice.value = 'TMDB API key verified!'
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'TMDB test failed'
  }
}

async function createLibrary() {
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/libraries', {
      method: 'POST',
      body: JSON.stringify({
        name: libName.value.trim(),
        media_type: libType.value,
        default_tier: libTier.value.trim() || '1080p',
        default_quality_profile_id: libProfileId.value || undefined,
        default_monitor_preset: libMonitorPreset.value,
        default_minimum_availability: libMinAvailability.value,
        default_use_season_folders: libUseSeasonFolders.value,
        root_paths: libPath.value.trim() ? [libPath.value.trim()] : [],
      }),
    })
    libPath.value = ''
    showBrowser.value = false
    notice.value = `Library '${libName.value}' created`
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to create library'
  }
}

async function deleteLibrary(id: string) {
  await apiFetch(`/api/v1/libraries/${id}`, { method: 'DELETE' })
  await load()
}

async function scanLibrary(id: string) {
  error.value = null
  notice.value = null
  scanningId.value = id
  try {
    const res = await apiFetch<{ items_discovered: number; files_indexed: number }>(
      `/api/v1/libraries/${id}/scan`,
      { method: 'POST' },
    )
    notice.value = `Scan complete: ${res.items_discovered} title(s), ${res.files_indexed} file(s)`
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Scan failed'
  } finally {
    scanningId.value = null
  }
}
</script>

<template>
  <div class="space-y-6">
    <div
      v-if="notice"
      class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-300"
    >
      <CircleCheck class="size-4" />
      {{ notice }}
    </div>
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
    >
      {{ error }}
    </div>

    <!-- TMDB Metadata -->
    <Card>
      <CardHeader>
        <CardTitle class="flex items-center gap-2">
          <KeyRound class="size-4" />
          Metadata (TMDB)
          <Badge v-if="tmdbConfigured" variant="success" class="text-[10px]">Configured</Badge>
        </CardTitle>
        <CardDescription>
          Used to fetch posters, overviews, and unify multi-version titles across libraries.
        </CardDescription>
      </CardHeader>
      <CardContent class="flex flex-wrap gap-2">
        <Input
          v-model="tmdbKey"
          type="password"
          placeholder="Paste TMDB v3 API key or v4 Read Access Token"
          class="max-w-md"
        />
        <Button size="sm" variant="outline" :disabled="!tmdbKey.trim()" @click="testTmdb">
          Test Key
        </Button>
        <Button size="sm" :disabled="!tmdbKey.trim()" @click="saveTmdb">Save Key</Button>
      </CardContent>
    </Card>

    <!-- Libraries & Root Folders -->
    <Card>
      <CardHeader>
        <CardTitle class="flex items-center gap-2">
          <FolderPlus class="size-4" />
          Libraries &amp; Root Folders
        </CardTitle>
        <CardDescription>
          Define Movies, TV Shows, Anime, Music, Audiobooks, or Books libraries and attach mounted folders.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="divide-y rounded-md border">
          <div
            v-for="lib in libraries"
            :key="lib.id"
            class="flex flex-wrap items-center justify-between gap-3 p-3"
          >
            <div class="space-y-1">
              <div class="flex flex-wrap items-center gap-2 text-sm font-medium">
                {{ lib.name }}
                <Badge variant="secondary" class="text-[10px] uppercase">{{ lib.media_type }}</Badge>
                <Badge variant="outline" class="text-[10px]">{{ lib.default_tier }}</Badge>
                <select
                  :value="lib.default_quality_profile_id ?? ''"
                  class="h-6 rounded border border-input bg-background px-1.5 text-[11px] font-normal text-muted-foreground"
                  title="Default Quality Profile"
                  @change="updateLibraryDefaultProfile(lib, ($event.target as HTMLSelectElement).value)"
                >
                  <option value="">Auto Profile</option>
                  <option v-for="p in profiles" :key="p.id" :value="p.id">
                    {{ p.name }}
                  </option>
                </select>
              </div>
              <div
                v-for="rf in lib.root_folders"
                :key="rf.id"
                class="flex items-center gap-2 font-mono text-xs text-muted-foreground"
              >
                <span>{{ rf.path }}</span>
                <Badge :variant="rf.health.exists && rf.health.readable ? 'success' : 'destructive'" class="text-[10px]">
                  {{ rf.health.exists && rf.health.readable ? 'OK' : 'Missing' }}
                </Badge>
              </div>
            </div>
            <div class="flex gap-2">
              <Button
                size="sm"
                variant="outline"
                :disabled="scanningId === lib.id"
                @click="scanLibrary(lib.id)"
              >
                <Play class="size-3.5" />
                {{ scanningId === lib.id ? 'Scanning…' : 'Scan' }}
              </Button>
              <Button size="icon" variant="ghost" @click="deleteLibrary(lib.id)">
                <Trash2 class="size-4 text-destructive" />
              </Button>
            </div>
          </div>
          <p v-if="libraries.length === 0" class="p-4 text-center text-xs text-muted-foreground">
            No libraries configured yet. Add one below.
          </p>
        </div>

        <div class="space-y-3 border-t pt-4">
          <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
            <div class="space-y-1">
              <Label>Media Type</Label>
              <select
                v-model="libType"
                class="flex h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
              >
                <option value="movies">Movies</option>
                <option value="tv">TV Shows</option>
                <option value="anime">Anime</option>
                <option value="music">Music</option>
                <option value="audiobooks">Audiobooks</option>
                <option value="books">Books</option>
              </select>
            </div>
            <div class="space-y-1">
              <Label>Library Name</Label>
              <Input v-model="libName" placeholder="e.g. 4K Movies" />
            </div>
            <div class="space-y-1">
              <Label>Default Tier</Label>
              <Input v-model="libTier" placeholder="1080p / 4K / Lossless" />
            </div>
            <div class="space-y-1">
              <Label>Default Quality Profile</Label>
              <select
                v-model="libProfileId"
                class="flex h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
              >
                <option value="">Auto (match tier)</option>
                <option v-for="p in profiles" :key="p.id" :value="p.id">
                  {{ p.name }}
                </option>
              </select>
            </div>
          </div>
          <div v-if="libType === 'movies' || libType === 'tv' || libType === 'anime'" class="grid gap-3 sm:grid-cols-3">
            <div v-if="libType === 'movies'" class="space-y-1">
              <Label class="text-xs">Default Min. Availability</Label>
              <select
                v-model="libMinAvailability"
                class="flex h-8 w-full rounded-md border border-input bg-background px-2 text-xs"
              >
                <option v-for="opt in MINIMUM_AVAILABILITY_OPTIONS" :key="opt.value" :value="opt.value">
                  {{ opt.label }}
                </option>
              </select>
            </div>
            <template v-else>
              <div class="space-y-1">
                <Label class="text-xs">Default Monitor Preset</Label>
                <select
                  v-model="libMonitorPreset"
                  class="flex h-8 w-full rounded-md border border-input bg-background px-2 text-xs"
                >
                  <option v-for="opt in MONITOR_PRESET_OPTIONS" :key="opt.value" :value="opt.value">
                    {{ opt.label }}
                  </option>
                </select>
              </div>
              <div class="flex items-end pb-1">
                <label class="flex items-center gap-2 text-xs cursor-pointer">
                  <input v-model="libUseSeasonFolders" type="checkbox" class="accent-primary" />
                  Use Season Folders
                </label>
              </div>
            </template>
          </div>
          <div class="flex gap-2">
            <Input v-model="libPath" placeholder="/data/media/movies" class="font-mono text-xs" />
            <Button size="sm" variant="outline" @click="showBrowser = !showBrowser">Browse</Button>
            <Button size="sm" @click="createLibrary">
              <Plus class="size-3.5" />
              Add Library
            </Button>
          </div>
          <FolderBrowser
            v-if="showBrowser"
            :initial-path="libPath || '/'"
            @select="(p) => { libPath = p; showBrowser = false }"
            @cancel="showBrowser = false"
          />
        </div>
      </CardContent>
    </Card>
  </div>
</template>

<script setup lang="ts">
import { ArrowUp, Check, Folder, FolderOpen } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'

const { t } = useI18n()

interface FsEntry {
  name: string
  path: string
  is_dir: boolean
}

interface BrowsePayload {
  current_path: string
  parent_path: string | null
  health: {
    exists: boolean
    is_dir: boolean
    readable: boolean
    writable: boolean
    free_bytes: number | null
    total_bytes: number | null
  }
  directories: FsEntry[]
}

function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || bytes < 0) return ''
  const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB']
  let v = bytes
  let idx = 0
  while (v >= 1024 && idx < units.length - 1) {
    v /= 1024
    idx += 1
  }
  return `${v >= 100 ? v.toFixed(0) : v.toFixed(1)} ${units[idx]}`
}

const props = defineProps<{
  initialPath?: string
}>()

const emit = defineEmits<{
  select: [path: string]
  cancel: []
}>()

const currentPath = ref(props.initialPath || '/')
const manualPath = ref(props.initialPath || '/')
const data = ref<BrowsePayload | null>(null)
const error = ref<string | null>(null)
const loading = ref(false)

async function load(path: string) {
  loading.value = true
  error.value = null
  try {
    const res = await apiFetch<BrowsePayload>(
      `/api/v1/system/fs/browse?path=${encodeURIComponent(path)}`,
    )
    data.value = res
    currentPath.value = res.current_path
    manualPath.value = res.current_path
  } catch (err) {
    error.value = formatApiError(err, 'folderBrowser.browseFailed')
  } finally {
    loading.value = false
  }
}

onMounted(() => load(currentPath.value))
</script>

<template>
  <div class="space-y-3 rounded-lg border bg-background p-4">
    <div class="flex items-center gap-2">
      <Input
        v-model="manualPath"
        :aria-label="t('folderBrowser.pathAria')"
        placeholder="/data/media/movies"
        class="min-w-0 flex-1 h-10 sm:h-8 font-mono text-base sm:text-xs"
        @keyup.enter="load(manualPath)"
      />
      <Button size="sm" variant="outline" class="h-10 sm:h-8 shrink-0" :disabled="loading" @click="load(manualPath)">
        {{ t('folderBrowser.go') }}
      </Button>
      <Button
        v-if="data?.parent_path"
        size="sm"
        variant="outline"
        class="h-10 sm:h-8 shrink-0"
        :title="t('folderBrowser.parentDirectory')"
        :aria-label="t('folderBrowser.parentDirectory')"
        @click="load(data.parent_path)"
      >
        <ArrowUp class="size-3.5" />
      </Button>
    </div>

    <div v-if="error" class="text-xs text-destructive">{{ error }}</div>

    <div v-if="data" class="flex flex-wrap items-center gap-2 text-xs">
      <Badge :variant="data.health.exists && data.health.readable ? 'success' : 'destructive'">
        {{ data.health.exists && data.health.readable ? t('folderBrowser.readable') : t('folderBrowser.unavailable') }}
      </Badge>
      <Badge v-if="data.health.writable" variant="outline">{{ t('folderBrowser.writable') }}</Badge>
      <Badge
        v-else-if="data.health.exists && data.health.readable"
        variant="outline"
        class="border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-300"
      >
        {{ t('folderBrowser.readOnly') }}
      </Badge>
      <span
        v-if="data.health.free_bytes != null && data.health.total_bytes != null"
        class="font-mono text-[11px] text-muted-foreground"
      >
        {{ t('folderBrowser.freeOfTotal', { free: formatBytes(data.health.free_bytes), total: formatBytes(data.health.total_bytes) }) }}
      </span>
      <span class="min-w-0 truncate font-mono text-muted-foreground">{{ data.current_path }}</span>
    </div>

    <div class="max-h-48 overflow-y-auto rounded-md border divide-y text-xs">
      <button
        v-for="dir in data?.directories ?? []"
        :key="dir.path"
        type="button"
        class="flex min-h-10 sm:min-h-8 w-full items-center gap-2 px-3 py-2 text-left hover:bg-accent transition-colors cursor-pointer"
        @click="load(dir.path)"
      >
        <Folder class="size-3.5 shrink-0 text-muted-foreground" />
        <span class="truncate font-mono">{{ dir.name }}</span>
      </button>
      <div
        v-if="data && data.directories.length === 0"
        class="flex items-center justify-center gap-2 py-6 text-muted-foreground"
      >
        <FolderOpen class="size-4" />
        <span v-if="!data.health.exists">{{ t('folderBrowser.dirDoesNotExist') }}</span>
        <span v-else-if="!data.health.is_dir">{{ t('folderBrowser.notADirectory') }}</span>
        <span v-else-if="!data.health.readable">{{ t('folderBrowser.notReadable') }}</span>
        <span v-else>{{ t('folderBrowser.noSubdirectories') }}</span>
      </div>
    </div>

    <div class="flex justify-end gap-2">
      <Button size="sm" variant="ghost" class="h-10 sm:h-8" @click="emit('cancel')">{{ t('common.cancel') }}</Button>
      <Button
        size="sm"
        class="h-10 sm:h-8"
        :disabled="!data?.health.exists || !data?.health.is_dir || !data?.health.readable"
        @click="emit('select', currentPath)"
      >
        <Check class="size-3.5" />
        {{ t('folderBrowser.selectThisFolder') }}
      </Button>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ArrowUp, Check, Folder, FolderOpen } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { ApiError, apiFetch } from '@/lib/api'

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
  }
  directories: FsEntry[]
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
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to browse directory'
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
        placeholder="/data/media/movies"
        class="font-mono text-xs"
        @keyup.enter="load(manualPath)"
      />
      <Button size="sm" variant="outline" :disabled="loading" @click="load(manualPath)">
        Go
      </Button>
      <Button
        v-if="data?.parent_path"
        size="sm"
        variant="outline"
        title="Parent directory"
        @click="load(data.parent_path)"
      >
        <ArrowUp class="size-3.5" />
      </Button>
    </div>

    <div v-if="error" class="text-xs text-destructive">{{ error }}</div>

    <div v-if="data" class="flex items-center gap-2 text-xs">
      <Badge :variant="data.health.exists && data.health.readable ? 'success' : 'destructive'">
        {{ data.health.exists && data.health.readable ? 'Readable' : 'Unavailable' }}
      </Badge>
      <Badge v-if="data.health.writable" variant="outline">Writable</Badge>
      <span class="truncate font-mono text-muted-foreground">{{ data.current_path }}</span>
    </div>

    <div class="max-h-48 overflow-y-auto rounded-md border divide-y text-xs">
      <button
        v-for="dir in data?.directories ?? []"
        :key="dir.path"
        type="button"
        class="flex w-full items-center gap-2 px-3 py-2 text-left hover:bg-accent transition-colors cursor-pointer"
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
        No subdirectories
      </div>
    </div>

    <div class="flex justify-end gap-2">
      <Button size="sm" variant="ghost" @click="emit('cancel')">Cancel</Button>
      <Button
        size="sm"
        :disabled="!data?.health.exists || !data?.health.is_dir"
        @click="emit('select', currentPath)"
      >
        <Check class="size-3.5" />
        Select This Folder
      </Button>
    </div>
  </div>
</template>

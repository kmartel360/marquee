<script setup lang="ts">
import { ArrowLeft, FileVideo, Layers } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import AppShell from '@/components/AppShell.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { ApiError, apiFetch } from '@/lib/api'

interface MediaFile {
  id: string
  relative_path: string
  size_bytes: number
  resolution: string | null
  video_codec: string | null
  hdr_format: string | null
  audio_codec: string | null
  audio_channels: string | null
  release_group: string | null
  quality_source: string | null
}

interface VersionTarget {
  id: string
  label: string
  folder_path: string
  edition: string | null
  files: MediaFile[]
}

interface MediaItemDetail {
  id: string
  media_type: string
  tmdb_id: number | null
  title: string
  year: number | null
  overview: string | null
  poster_url: string | null
  status: string
  versions: VersionTarget[]
}

const route = useRoute()
const item = ref<MediaItemDetail | null>(null)
const error = ref<string | null>(null)

function formatSize(bytes: number): string {
  if (bytes <= 0) return '0 B'
  const gb = bytes / (1024 * 1024 * 1024)
  if (gb >= 1) return `${gb.toFixed(2)} GB`
  const mb = bytes / (1024 * 1024)
  return `${mb.toFixed(1)} MB`
}

onMounted(async () => {
  try {
    item.value = await apiFetch<MediaItemDetail>(`/api/v1/library/items/${route.params.id}`)
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load media item'
  }
})
</script>

<template>
  <AppShell :title="item?.title ?? 'Media Details'">
    <div class="mx-auto max-w-5xl space-y-6">
      <RouterLink to="/">
        <Button size="sm" variant="ghost">
          <ArrowLeft class="size-4" />
          Back to Library
        </Button>
      </RouterLink>

      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
      >
        {{ error }}
      </div>

      <div v-if="item" class="grid gap-6 md:grid-cols-[200px_1fr]">
        <div class="overflow-hidden rounded-xl border bg-muted aspect-[2/3]">
          <img
            v-if="item.poster_url"
            :src="item.poster_url"
            :alt="item.title"
            class="h-full w-full object-cover"
          />
        </div>

        <div class="space-y-4">
          <div>
            <div class="flex flex-wrap items-center gap-2">
              <h1 class="text-2xl font-semibold tracking-tight">{{ item.title }}</h1>
              <span v-if="item.year" class="text-lg text-muted-foreground">({{ item.year }})</span>
              <Badge variant="secondary" class="uppercase">{{ item.media_type }}</Badge>
              <Badge v-if="item.tmdb_id" variant="outline" class="font-mono text-xs">
                TMDB #{{ item.tmdb_id }}
              </Badge>
            </div>
            <p v-if="item.overview" class="mt-3 text-sm leading-relaxed text-muted-foreground">
              {{ item.overview }}
            </p>
          </div>

          <Card v-for="v in item.versions" :key="v.id">
            <CardHeader>
              <CardTitle class="flex items-center gap-2 text-base">
                <Layers class="size-4" />
                Version Target: {{ v.label }}
                <Badge v-if="v.edition" variant="outline">{{ v.edition }}</Badge>
              </CardTitle>
              <CardDescription class="font-mono text-xs">{{ v.folder_path }}</CardDescription>
            </CardHeader>
            <CardContent class="divide-y text-xs">
              <div v-for="f in v.files" :key="f.id" class="space-y-1.5 py-2.5">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex items-center gap-2 font-mono">
                    <FileVideo class="size-3.5 shrink-0 text-muted-foreground" />
                    <span class="break-all">{{ f.relative_path }}</span>
                  </div>
                  <span class="shrink-0 text-muted-foreground">{{ formatSize(f.size_bytes) }}</span>
                </div>
                <div class="flex flex-wrap gap-1.5 pl-5">
                  <Badge v-if="f.resolution" variant="secondary">{{ f.resolution }}</Badge>
                  <Badge v-if="f.quality_source" variant="outline">{{ f.quality_source }}</Badge>
                  <Badge v-if="f.hdr_format" variant="success">{{ f.hdr_format }}</Badge>
                  <Badge v-if="f.video_codec" variant="outline">{{ f.video_codec }}</Badge>
                  <Badge v-if="f.audio_codec" variant="outline">
                    {{ f.audio_codec }} {{ f.audio_channels ?? '' }}
                  </Badge>
                  <Badge v-if="f.release_group" variant="secondary">-{{ f.release_group }}</Badge>
                </div>
              </div>
            </CardContent>
          </Card>
        </div>
      </div>
    </div>
  </AppShell>
</template>

<script setup lang="ts">
import { SlidersHorizontal, LoaderCircle, X } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { apiFetch } from '@/lib/api'

export interface ReleaseProfileItem {
  id: string
  name: string
  enabled: boolean
  required: string[]
  ignored: string[]
  indexer_id: string | null
  tags: string[]
}

export interface IndexerChoice {
  id: string
  name: string
  protocol: string
}

const props = defineProps<{
  open: boolean
  profile: ReleaseProfileItem | null
  indexers: IndexerChoice[]
}>()

const emit = defineEmits<{
  close: []
  saved: []
}>()

const name = ref('')
const enabled = ref(true)
const requiredText = ref('')
const ignoredText = ref('')
const indexerId = ref('')
const tagsText = ref('')
const saving = ref(false)
const error = ref<string | null>(null)

const isEditing = computed(() => props.profile !== null)

watch(
  () => [props.open, props.profile] as const,
  ([isOpen, prof]) => {
    if (!isOpen) return
    error.value = null
    if (prof) {
      name.value = prof.name
      enabled.value = prof.enabled
      requiredText.value = prof.required.join('\n')
      ignoredText.value = prof.ignored.join('\n')
      indexerId.value = prof.indexer_id ?? ''
      tagsText.value = prof.tags.join(', ')
    } else {
      name.value = ''
      enabled.value = true
      requiredText.value = ''
      ignoredText.value = ''
      indexerId.value = ''
      tagsText.value = ''
    }
  },
  { immediate: true },
)

function parseTerms(raw: string): string[] {
  return raw
    .split(/[\n,]+/)
    .map((s) => s.trim())
    .filter((s) => s.length > 0)
}

async function save() {
  error.value = null
  const trimmedName = name.value.trim()
  if (!trimmedName) {
    error.value = 'Profile name is required.'
    return
  }
  const required = parseTerms(requiredText.value)
  const ignored = parseTerms(ignoredText.value)
  if (required.length === 0 && ignored.length === 0) {
    error.value = 'Add at least one Must Contain or Must Not Contain term.'
    return
  }

  saving.value = true
  try {
    const payload = {
      name: trimmedName,
      enabled: enabled.value,
      required,
      ignored,
      indexer_id: indexerId.value || null,
      tags: parseTerms(tagsText.value),
    }
    if (props.profile) {
      await apiFetch(`/api/v1/indexers/release-profiles/${props.profile.id}`, {
        method: 'PUT',
        body: JSON.stringify(payload),
      })
    } else {
      await apiFetch('/api/v1/indexers/release-profiles', {
        method: 'POST',
        body: JSON.stringify(payload),
      })
    }
    emit('saved')
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Failed to save release profile'
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <div
    v-if="open"
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-3 sm:p-4"
    role="dialog"
    aria-modal="true"
    aria-label="Release Profile"
    @click.self="!saving && emit('close')"
  >
    <div class="flex max-h-[90dvh] w-full max-w-lg flex-col overflow-hidden rounded-xl border bg-card shadow-xl">
      <!-- Header -->
      <div class="flex items-center justify-between border-b px-4 py-3 sm:px-5">
        <div class="flex min-w-0 items-center gap-2">
          <SlidersHorizontal class="size-4 shrink-0 text-primary" />
          <h2 class="truncate text-base font-semibold">
            {{ isEditing ? `Edit Release Profile — ${profile?.name}` : 'Add Release Profile' }}
          </h2>
        </div>
        <Button
          size="icon"
          variant="ghost"
          class="size-9 sm:size-8 shrink-0"
          :disabled="saving"
          aria-label="Close"
          @click="emit('close')"
        >
          <X class="size-4" />
        </Button>
      </div>

      <!-- Body -->
      <div class="min-h-0 flex-1 space-y-4 overflow-y-auto p-4 sm:p-5">
        <div
          v-if="error"
          role="alert"
          class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive wrap-anywhere"
        >
          {{ error }}
        </div>

        <div class="space-y-1.5">
          <Label for="rp-name">Name</Label>
          <Input
            id="rp-name"
            v-model="name"
            placeholder="e.g. Anime Subs / No Hardsubs"
            class="text-base sm:text-sm"
          />
        </div>

        <label class="flex items-center gap-2.5 text-sm">
          <input
            v-model="enabled"
            type="checkbox"
            class="size-4 rounded border-input accent-primary"
          />
          <span>Enabled</span>
        </label>

        <div class="space-y-1.5">
          <Label for="rp-required">Must Contain (one per line or comma-separated)</Label>
          <textarea
            id="rp-required"
            v-model="requiredText"
            rows="3"
            placeholder="SubsPlease&#10;/erai[-.]raws/i"
            class="w-full rounded-md border border-input bg-background px-3 py-2 font-mono text-base sm:text-sm"
          />
          <p class="text-xs text-muted-foreground">
            Release must match at least one term. Use <code class="rounded bg-muted px-1">/regex/i</code> for regular expressions.
          </p>
        </div>

        <div class="space-y-1.5">
          <Label for="rp-ignored">Must Not Contain (one per line or comma-separated)</Label>
          <textarea
            id="rp-ignored"
            v-model="ignoredText"
            rows="3"
            placeholder="KORSUB&#10;/\bHC\b/"
            class="w-full rounded-md border border-input bg-background px-3 py-2 font-mono text-base sm:text-sm"
          />
          <p class="text-xs text-muted-foreground">
            Any matching term immediately rejects the release during search and RSS sync.
          </p>
        </div>

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1.5">
            <Label for="rp-indexer">Scoped Indexer</Label>
            <select
              id="rp-indexer"
              v-model="indexerId"
              class="h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 text-base sm:text-sm"
            >
              <option value="">Any Indexer</option>
              <option v-for="idx in indexers" :key="idx.id" :value="idx.id">
                {{ idx.name }} ({{ idx.protocol }})
              </option>
            </select>
          </div>

          <div class="space-y-1.5">
            <Label for="rp-tags">Scoped Tags</Label>
            <Input
              id="rp-tags"
              v-model="tagsText"
              placeholder="anime, kids (blank = all)"
              class="text-base sm:text-sm"
            />
          </div>
        </div>
      </div>

      <!-- Footer -->
      <div class="flex shrink-0 items-center justify-end gap-2 border-t px-4 py-3 sm:px-5">
        <Button
          size="sm"
          variant="outline"
          class="h-10 sm:h-9"
          :disabled="saving"
          @click="emit('close')"
        >
          Cancel
        </Button>
        <Button
          size="sm"
          class="h-10 sm:h-9"
          :disabled="saving"
          @click="save"
        >
          <LoaderCircle v-if="saving" class="mr-1.5 size-4 animate-spin" />
          {{ isEditing ? 'Save Changes' : 'Create Profile' }}
        </Button>
      </div>
    </div>
  </div>
</template>

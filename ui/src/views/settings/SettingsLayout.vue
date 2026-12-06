<script setup lang="ts">
import { ArrowLeft } from 'lucide-vue-next'
import { computed, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { findSettingsItem, SETTINGS_NAV_GROUPS } from '@/lib/settingsNav'
import { useShellStore } from '@/stores/shell'

const route = useRoute()
const router = useRouter()
const shell = useShellStore()

const activeMatch = computed(() => findSettingsItem(route.path))

watch(
  activeMatch,
  (match) => {
    shell.setTitle(match ? `Settings · ${match.item.label}` : 'Settings')
  },
  { immediate: true },
)

function onMobileSelect(event: Event) {
  const target = (event.target as HTMLSelectElement).value
  if (target && target !== route.path) {
    router.push(target)
  }
}
</script>

<template>
  <div class="mx-auto max-w-5xl space-y-6">
    <!-- Mobile Navigation (< md) -->
    <div class="flex items-center gap-2 md:hidden">
      <RouterLink
        to="/"
        class="inline-flex h-10 shrink-0 items-center gap-1.5 rounded-md border bg-card px-3 text-xs font-medium text-muted-foreground hover:text-foreground sm:h-9"
      >
        <ArrowLeft class="size-3.5" />
        Back
      </RouterLink>
      <select
        :value="route.path"
        aria-label="Select settings section"
        class="h-10 min-w-0 flex-1 rounded-md border border-input bg-background px-3 text-base sm:h-9 sm:text-sm"
        @change="onMobileSelect"
      >
        <optgroup v-for="group in SETTINGS_NAV_GROUPS" :key="group.id" :label="group.label">
          <option v-for="item in group.items" :key="item.to" :value="item.to">
            {{ item.label }}
          </option>
        </optgroup>
      </select>
    </div>

    <!-- Section Breadcrumb & Header -->
    <div v-if="activeMatch" class="border-b pb-4">
      <p class="text-xs font-medium text-muted-foreground">
        Settings / {{ activeMatch.group.label }}
      </p>
      <h1 class="mt-0.5 text-xl font-semibold tracking-tight">
        {{ activeMatch.item.label }}
      </h1>
      <p class="mt-0.5 text-sm text-muted-foreground">
        {{ activeMatch.item.description }}
      </p>
    </div>

    <RouterView />
  </div>
</template>

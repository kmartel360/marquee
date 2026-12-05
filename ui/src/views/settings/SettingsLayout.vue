<script setup lang="ts">
import { ArrowLeft, Search, X } from 'lucide-vue-next'
import { computed, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import AppShell from '@/components/AppShell.vue'
import { findSettingsItem, SETTINGS_NAV_GROUPS } from '@/lib/settingsNav'

const route = useRoute()
const router = useRouter()
const filterQuery = ref('')

const activeMatch = computed(() => findSettingsItem(route.path))

const filteredGroups = computed(() => {
  const q = filterQuery.value.trim().toLowerCase()
  if (!q) return SETTINGS_NAV_GROUPS

  return SETTINGS_NAV_GROUPS.map((group) => {
    const groupMatches = group.label.toLowerCase().includes(q)
    const items = groupMatches
      ? group.items
      : group.items.filter(
          (item) =>
            item.label.toLowerCase().includes(q) ||
            item.description.toLowerCase().includes(q) ||
            (item.keywords?.some((kw) => kw.includes(q)) ?? false),
        )
    return { ...group, items }
  }).filter((group) => group.items.length > 0)
})

function onMobileSelect(event: Event) {
  const target = (event.target as HTMLSelectElement).value
  if (target && target !== route.path) {
    router.push(target)
  }
}
</script>

<template>
  <AppShell :title="activeMatch ? `Settings · ${activeMatch.item.label}` : 'Settings'">
    <template #sidebar-header>
      <RouterLink
        to="/"
        class="inline-flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-sm font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
      >
        <ArrowLeft class="size-4 shrink-0" />
        <span>Back to Marquee</span>
      </RouterLink>
    </template>

    <template #sidebar-nav>
      <div class="space-y-4">
        <!-- Quick Filter -->
        <div class="relative">
          <Search class="pointer-events-none absolute left-2.5 top-2.5 size-3.5 text-muted-foreground" />
          <input
            v-model="filterQuery"
            type="search"
            aria-label="Filter settings"
            placeholder="Filter settings…"
            class="h-8 w-full rounded-md border border-input bg-background/80 pl-8 pr-7 text-xs text-foreground placeholder:text-muted-foreground focus-visible:border-ring focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring [&::-webkit-search-cancel-button]:hidden"
          />
          <button
            v-if="filterQuery.length > 0"
            type="button"
            aria-label="Clear settings filter"
            class="absolute right-2 top-2 text-muted-foreground hover:text-foreground cursor-pointer"
            @click="filterQuery = ''"
          >
            <X class="size-3.5" />
          </button>
        </div>

        <!-- Two-Level Grouped Nav -->
        <div v-if="filteredGroups.length > 0" class="space-y-4">
          <div v-for="group in filteredGroups" :key="group.id" class="space-y-1">
            <p class="px-2.5 pb-0.5 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              {{ group.label }}
            </p>
            <RouterLink
              v-for="item in group.items"
              :key="item.to"
              :to="item.to"
              class="flex items-center gap-2.5 rounded-md px-2.5 py-1.5 text-sm transition-colors"
              :class="
                route.path === item.to
                  ? 'bg-primary font-medium text-primary-foreground'
                  : 'text-muted-foreground hover:bg-accent/60 hover:text-foreground'
              "
            >
              <component :is="item.icon" class="size-4 shrink-0" />
              <span class="truncate">{{ item.label }}</span>
            </RouterLink>
          </div>
        </div>

        <p v-else class="px-2.5 py-4 text-center text-xs text-muted-foreground">
          No settings match “{{ filterQuery }}”
        </p>
      </div>
    </template>

    <div class="mx-auto max-w-5xl space-y-6">
      <!-- Mobile Navigation (< md) -->
      <div class="flex items-center gap-2 md:hidden">
        <RouterLink
          to="/"
          class="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-md border bg-card px-3 text-xs font-medium text-muted-foreground hover:text-foreground"
        >
          <ArrowLeft class="size-3.5" />
          Back
        </RouterLink>
        <select
          :value="route.path"
          aria-label="Select settings section"
          class="h-9 min-w-0 flex-1 rounded-md border border-input bg-background px-3 text-sm"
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
  </AppShell>
</template>

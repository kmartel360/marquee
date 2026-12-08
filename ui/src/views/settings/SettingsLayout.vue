<script setup lang="ts">
import { ArrowLeft } from 'lucide-vue-next'
import { computed, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRoute, useRouter } from 'vue-router'
import { findSettingsItem, SETTINGS_NAV_GROUPS } from '@/lib/settingsNav'
import { useShellStore } from '@/stores/shell'

const { t, locale } = useI18n()
const route = useRoute()
const router = useRouter()
const shell = useShellStore()

const activeMatch = computed(() => findSettingsItem(route.path))

watch(
  [activeMatch, locale],
  ([match]) => {
    shell.setTitle(
      match
        ? t('nav.settingsTitle', { section: t(match.item.labelKey) })
        : t('nav.settings'),
    )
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
        {{ t('common.back') }}
      </RouterLink>
      <select
        :value="route.path"
        :aria-label="t('nav.selectSettingsSection')"
        class="h-10 min-w-0 flex-1 rounded-md border border-input bg-background px-3 text-base sm:h-9 sm:text-sm"
        @change="onMobileSelect"
      >
        <optgroup v-for="group in SETTINGS_NAV_GROUPS" :key="group.id" :label="t(group.labelKey)">
          <option v-for="item in group.items" :key="item.to" :value="item.to">
            {{ t(item.labelKey) }}
          </option>
        </optgroup>
      </select>
    </div>

    <!-- Section Breadcrumb & Header -->
    <div v-if="activeMatch" class="border-b pb-4">
      <p class="text-xs font-medium text-muted-foreground">
        {{ t('nav.settingsBreadcrumb', { group: t(activeMatch.group.labelKey) }) }}
      </p>
      <h1 class="mt-0.5 text-xl font-semibold tracking-tight">
        {{ t(activeMatch.item.labelKey) }}
      </h1>
      <p class="mt-0.5 text-sm text-muted-foreground">
        {{ t(activeMatch.item.descriptionKey) }}
      </p>
    </div>

    <RouterView />
  </div>
</template>

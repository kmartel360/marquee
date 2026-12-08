<script setup lang="ts" generic="T extends string = string">
import type { Component } from 'vue'
import { useI18n } from 'vue-i18n'
import { Button } from '@/components/ui/button'

export interface PageTabItem<K extends string = string> {
  id: K
  label: string
  icon?: Component
  count?: number | string
}

defineProps<{
  modelValue: T
  tabs: readonly PageTabItem<T>[]
  ariaLabel?: string
}>()

const emit = defineEmits<{
  'update:modelValue': [value: T]
}>()

const { t } = useI18n()
</script>

<template>
  <div class="flex flex-wrap items-center justify-between gap-3 border-b border-border pb-3">
    <div class="scrollbar-none min-w-0 max-w-full overflow-x-auto">
      <div
        role="tablist"
        :aria-label="ariaLabel || t('pageTabs.defaultAriaLabel')"
        class="flex w-max items-center gap-1.5 whitespace-nowrap pr-1"
      >
        <Button
          v-for="tab in tabs"
          :key="tab.id"
          type="button"
          size="sm"
          role="tab"
          :aria-selected="modelValue === tab.id"
          :variant="modelValue === tab.id ? 'default' : 'ghost'"
          class="h-10 sm:h-8 shrink-0"
          @click="emit('update:modelValue', tab.id)"
        >
          <component :is="tab.icon" v-if="tab.icon" class="size-4 shrink-0" />
          <span>{{ tab.label }}</span>
          <span v-if="tab.count !== undefined" class="font-mono opacity-80">
            ({{ tab.count }})
          </span>
        </Button>
      </div>
    </div>

    <div v-if="$slots.actions" class="flex w-full min-w-0 items-center gap-2 sm:w-auto sm:shrink-0">
      <slot name="actions" />
    </div>
  </div>
</template>

<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import type { ScrubberModel, ScrubberTick } from '@/lib/libraryView'

const { t } = useI18n()

const props = defineProps<{
  model: ScrubberModel
  activeKey?: string | null
}>()

const emit = defineEmits<{
  jump: [tick: ScrubberTick]
}>()

const hudLabel = ref<string | null>(null)
const dragging = ref(false)
let lastDraggedKey: string | null = null
let handledPointerDown = false
let hudTimer: ReturnType<typeof setTimeout> | null = null

function triggerJump(tick: ScrubberTick) {
  if (!tick.active) return
  hudLabel.value = tick.key
  if (hudTimer) clearTimeout(hudTimer)
  hudTimer = setTimeout(() => {
    hudLabel.value = null
  }, 650)
  emit('jump', tick)
}

function handlePointerAt(clientX: number, clientY: number) {
  const el = document.elementFromPoint(clientX, clientY) as HTMLElement | null
  const key = el?.dataset?.scrubberKey
  if (!key || key === lastDraggedKey) return
  const tick = props.model.ticks.find((item) => item.key === key)
  if (tick && tick.active) {
    lastDraggedKey = key
    triggerJump(tick)
  }
}

function onPointerDown(e: PointerEvent) {
  dragging.value = true
  handledPointerDown = true
  lastDraggedKey = null
  handlePointerAt(e.clientX, e.clientY)
}

function onTickClick(tick: ScrubberTick) {
  if (handledPointerDown) {
    handledPointerDown = false
    return
  }
  triggerJump(tick)
}

function onWindowPointerMove(e: PointerEvent) {
  if (!dragging.value) return
  handlePointerAt(e.clientX, e.clientY)
}

function onWindowPointerUp() {
  dragging.value = false
  lastDraggedKey = null
}

onMounted(() => {
  window.addEventListener('pointermove', onWindowPointerMove)
  window.addEventListener('pointerup', onWindowPointerUp)
  window.addEventListener('pointercancel', onWindowPointerUp)
})

onBeforeUnmount(() => {
  window.removeEventListener('pointermove', onWindowPointerMove)
  window.removeEventListener('pointerup', onWindowPointerUp)
  window.removeEventListener('pointercancel', onWindowPointerUp)
  if (hudTimer) clearTimeout(hudTimer)
})
</script>

<template>
  <aside
    :aria-label="t('scrubber.ariaLabel')"
    class="sticky top-16 sm:top-20 flex max-h-[calc(100dvh-5rem)] sm:max-h-[calc(100dvh-6.5rem)] w-7 sm:w-14 shrink-0 select-none flex-col items-center rounded-lg sm:rounded-xl border bg-card/80 sm:bg-card/70 px-0.5 sm:px-1 py-1.5 sm:py-2 backdrop-blur-xs"
    style="touch-action: none"
    @pointerdown="onPointerDown"
  >
    <div
      class="mb-1 hidden sm:block w-full truncate border-b pb-1 text-center text-[10px] font-semibold uppercase tracking-wider text-muted-foreground"
      :title="t('scrubber.jumpIndexTitle', { label: model.label })"
    >
      {{ model.label }}
    </div>

    <div class="flex w-full flex-1 flex-col items-center justify-between gap-0.5 overflow-y-auto py-0.5">
      <button
        v-for="tick in model.ticks"
        :key="tick.key"
        type="button"
        :data-scrubber-key="tick.key"
        :disabled="!tick.active"
        class="w-full truncate rounded px-0.5 py-0.5 text-center font-mono text-[10px] sm:text-[11px] leading-tight transition-colors"
        :class="[
          !tick.active
            ? 'cursor-default text-muted-foreground/30'
            : activeKey === tick.key
              ? 'cursor-pointer bg-primary font-semibold text-primary-foreground'
              : 'cursor-pointer font-medium text-foreground/85 hover:bg-accent hover:text-accent-foreground',
        ]"
        @click="onTickClick(tick)"
      >
        {{ tick.key }}
      </button>
    </div>

    <!-- Floating HUD pill while jumping/scrubbing -->
    <Transition
      enter-active-class="transition duration-100 ease-out"
      enter-from-class="opacity-0 scale-95"
      enter-to-class="opacity-100 scale-100"
      leave-active-class="transition duration-150 ease-in"
      leave-from-class="opacity-100 scale-100"
      leave-to-class="opacity-0 scale-95"
    >
      <div
        v-if="hudLabel"
        class="pointer-events-none fixed right-10 sm:right-16 top-1/2 z-50 -translate-y-1/2 rounded-xl border bg-primary px-4 py-2 text-lg font-bold text-primary-foreground shadow-xl"
      >
        {{ hudLabel }}
      </div>
    </Transition>
  </aside>
</template>

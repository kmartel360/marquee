<script setup lang="ts">
import { Check, Monitor, Moon, RotateCcw, Sun } from 'lucide-vue-next'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { RADIUS_OPTIONS, THEME_PRESETS, type ColorMode } from '@/lib/themes'
import { useAppearanceStore } from '@/stores/appearance'

const appearance = useAppearanceStore()

const COLOR_MODES: { id: ColorMode; label: string; description: string; icon: typeof Moon }[] = [
  {
    id: 'dark',
    label: 'Dark',
    description: 'Low-glare dark interface for theater & evening browsing.',
    icon: Moon,
  },
  {
    id: 'light',
    label: 'Light',
    description: 'Bright high-contrast interface for daytime clarity.',
    icon: Sun,
  },
  {
    id: 'system',
    label: 'System',
    description: 'Automatically follows your operating system preference.',
    icon: Monitor,
  },
]
</script>

<template>
  <div class="space-y-6">
    <div
      v-if="appearance.saveError"
      class="rounded-md border border-destructive/40 bg-destructive/10 px-3.5 py-2.5 text-xs text-destructive"
    >
      {{ appearance.saveError }}
    </div>

    <!-- Color Mode -->
    <Card>
      <CardHeader class="flex-row items-start justify-between gap-4 space-y-0">
        <div>
          <CardTitle class="text-base">Color Mode</CardTitle>
          <CardDescription>
            Choose dark, light, or follow your system preference. You can also toggle quickly from the top-right bar.
          </CardDescription>
        </div>
        <Button size="sm" variant="outline" @click="appearance.resetDefaults()">
          <RotateCcw class="size-3.5" />
          Reset Defaults
        </Button>
      </CardHeader>
      <CardContent>
        <div class="grid gap-3 sm:grid-cols-3">
          <button
            v-for="mode in COLOR_MODES"
            :key="mode.id"
            type="button"
            class="flex cursor-pointer flex-col items-start gap-2 rounded-lg border p-3.5 text-left transition-colors"
            :class="
              appearance.colorMode === mode.id
                ? 'border-primary bg-accent/60 ring-1 ring-primary'
                : 'bg-background/50 hover:bg-accent/40'
            "
            @click="appearance.setColorMode(mode.id)"
          >
            <div class="flex w-full items-center justify-between">
              <div class="flex items-center gap-2">
                <component :is="mode.icon" class="size-4 text-primary" />
                <span class="text-sm font-medium">{{ mode.label }}</span>
              </div>
              <Check v-if="appearance.colorMode === mode.id" class="size-4 text-primary" />
            </div>
            <p class="text-xs text-muted-foreground">{{ mode.description }}</p>
          </button>
        </div>
      </CardContent>
    </Card>

    <!-- Color Theme Presets -->
    <Card>
      <CardHeader>
        <CardTitle class="text-base">Color Theme</CardTitle>
        <CardDescription>
          Pick a color palette for accents and surfaces. Every theme adapts cleanly to both dark and light mode.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
          <button
            v-for="preset in THEME_PRESETS"
            :key="preset.id"
            type="button"
            class="flex cursor-pointer flex-col gap-2.5 rounded-lg border p-3 text-left transition-colors"
            :class="
              appearance.theme === preset.id
                ? 'border-primary bg-accent/60 ring-1 ring-primary'
                : 'bg-background/50 hover:bg-accent/40'
            "
            @click="appearance.setTheme(preset.id)"
          >
            <!-- Miniature theme swatch preview -->
            <div
              class="flex h-10 w-full items-center justify-between rounded-md border px-2.5"
              :style="{
                backgroundColor: (appearance.resolvedDark ? preset.swatches.dark : preset.swatches.light)[0],
              }"
            >
              <div class="flex items-center gap-1.5">
                <span
                  class="size-4 rounded-sm border border-white/15"
                  :style="{
                    backgroundColor: (appearance.resolvedDark ? preset.swatches.dark : preset.swatches.light)[1],
                  }"
                />
                <span
                  class="h-2.5 w-10 rounded-sm"
                  :style="{
                    backgroundColor: (appearance.resolvedDark ? preset.swatches.dark : preset.swatches.light)[2],
                  }"
                />
              </div>
              <span
                class="size-3.5 rounded-full"
                :style="{
                  backgroundColor: (appearance.resolvedDark ? preset.swatches.dark : preset.swatches.light)[2],
                }"
              />
            </div>

            <div class="space-y-0.5">
              <div class="flex items-center justify-between gap-2">
                <span class="text-sm font-medium">{{ preset.name }}</span>
                <Check v-if="appearance.theme === preset.id" class="size-4 shrink-0 text-primary" />
              </div>
              <p class="text-xs text-muted-foreground">{{ preset.description }}</p>
            </div>
          </button>
        </div>
      </CardContent>
    </Card>

    <!-- Corner Radius -->
    <Card>
      <CardHeader>
        <CardTitle class="text-base">Corner Radius</CardTitle>
        <CardDescription>
          Adjust how sharp or rounded cards, buttons, posters, and inputs appear across Marquee.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
          <button
            v-for="opt in RADIUS_OPTIONS"
            :key="opt.id"
            type="button"
            class="flex cursor-pointer items-center justify-between gap-3 rounded-lg border p-3 text-left transition-colors"
            :class="
              appearance.radius === opt.id
                ? 'border-primary bg-accent/60 ring-1 ring-primary'
                : 'bg-background/50 hover:bg-accent/40'
            "
            @click="appearance.setRadius(opt.id)"
          >
            <div class="flex items-center gap-2.5">
              <div
                class="size-6 border-2 border-primary/80 bg-primary/15"
                :style="{ borderRadius: opt.value }"
              />
              <div>
                <p class="text-sm font-medium">{{ opt.label }}</p>
                <p class="font-mono text-[11px] text-muted-foreground">{{ opt.pxLabel }}</p>
              </div>
            </div>
            <Check v-if="appearance.radius === opt.id" class="size-4 shrink-0 text-primary" />
          </button>
        </div>
      </CardContent>
    </Card>

    <!-- Live Preview -->
    <Card>
      <CardHeader>
        <CardTitle class="text-base">Live Preview</CardTitle>
        <CardDescription>Preview how buttons, badges, inputs, and cards look with your current settings.</CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="flex flex-wrap items-center gap-2">
          <Button size="sm">Primary Action</Button>
          <Button size="sm" variant="secondary">Secondary</Button>
          <Button size="sm" variant="outline">Outline</Button>
          <Button size="sm" variant="destructive">Delete</Button>
          <Badge>4K Remux</Badge>
          <Badge variant="secondary">Dolby Vision</Badge>
          <Badge variant="outline">Monitored</Badge>
        </div>
        <div class="flex flex-wrap items-center gap-3">
          <Input placeholder="Search library titles…" class="max-w-xs" readonly />
          <div class="flex items-center gap-2 rounded-lg border bg-background px-3 py-2 text-xs">
            <span class="size-2.5 rounded-full bg-primary" />
            <span class="font-medium">Active Accent</span>
            <span class="text-muted-foreground">· {{ appearance.resolvedDark ? 'Dark' : 'Light' }}</span>
          </div>
        </div>
      </CardContent>
    </Card>
  </div>
</template>

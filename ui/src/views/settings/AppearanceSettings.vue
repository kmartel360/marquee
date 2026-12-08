<script setup lang="ts">
import { Check, Globe, Monitor, Moon, RotateCcw, Sun } from 'lucide-vue-next'
import { useI18n } from 'vue-i18n'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { SUPPORTED_LOCALES, type LocalePreference } from '@/i18n'
import { RADIUS_OPTIONS, THEME_PRESETS, type ColorMode } from '@/lib/themes'
import { useAppearanceStore } from '@/stores/appearance'
import { useLocaleStore } from '@/stores/locale'

const { t } = useI18n()
const appearance = useAppearanceStore()
const localeStore = useLocaleStore()

function onLocaleChange(event: Event) {
  const target = event.target as HTMLSelectElement
  void localeStore.setLocale(target.value as LocalePreference)
}

const COLOR_MODES: { id: ColorMode; labelKey: string; descriptionKey: string; icon: typeof Moon }[] = [
  {
    id: 'dark',
    labelKey: 'appearance.modes.dark.label',
    descriptionKey: 'appearance.modes.dark.description',
    icon: Moon,
  },
  {
    id: 'light',
    labelKey: 'appearance.modes.light.label',
    descriptionKey: 'appearance.modes.light.description',
    icon: Sun,
  },
  {
    id: 'system',
    labelKey: 'appearance.modes.system.label',
    descriptionKey: 'appearance.modes.system.description',
    icon: Monitor,
  },
]
</script>

<template>
  <div class="space-y-6">
    <div
      v-if="appearance.saveError || localeStore.saveError"
      role="alert"
      class="rounded-lg border border-destructive/40 bg-destructive/10 px-4 py-2.5 text-sm text-destructive"
    >
      {{ appearance.saveError || localeStore.saveError }}
    </div>

    <!-- Language -->
    <Card>
      <CardHeader>
        <CardTitle class="flex items-center gap-2 text-base">
          <Globe class="size-4 text-primary" />
          {{ t('language.title') }}
        </CardTitle>
        <CardDescription>
          {{ t('language.description') }}
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-3">
        <div class="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
          <div class="min-w-0 flex-1 space-y-1.5 sm:max-w-xs">
            <Label for="ui-locale-select">{{ t('language.fieldLabel') }}</Label>
            <select
              id="ui-locale-select"
              :value="localeStore.preference"
              :disabled="localeStore.loading"
              class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 py-1 text-base sm:text-sm shadow-xs transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50"
              @change="onLocaleChange"
            >
              <option value="auto">{{ t('language.autoOption') }}</option>
              <option
                v-for="loc in SUPPORTED_LOCALES"
                :key="loc.code"
                :value="loc.code"
              >
                {{ loc.nativeName }}{{ loc.nativeName !== loc.name ? ` (${loc.name})` : '' }}
              </option>
            </select>
          </div>
          <div class="flex items-center gap-2 text-xs text-muted-foreground">
            <Badge variant="outline">
              {{ t('language.activeStatus', { language: localeStore.activeDefinition.nativeName }) }}
            </Badge>
          </div>
        </div>
        <p v-if="SUPPORTED_LOCALES.length <= 1" class="text-xs text-muted-foreground">
          {{ t('language.singleLocaleHint') }}
        </p>
      </CardContent>
    </Card>

    <!-- Color Mode -->
    <Card>
      <CardHeader class="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between space-y-0">
        <div>
          <CardTitle class="text-base">{{ t('appearance.colorModeTitle') }}</CardTitle>
          <CardDescription>
            {{ t('appearance.colorModeDescription') }}
          </CardDescription>
        </div>
        <Button size="sm" variant="outline" @click="appearance.resetDefaults()">
          <RotateCcw class="size-3.5" />
          {{ t('common.resetDefaults') }}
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
                <span class="text-sm font-medium">{{ t(mode.labelKey) }}</span>
              </div>
              <Check v-if="appearance.colorMode === mode.id" class="size-4 text-primary" />
            </div>
            <p class="text-xs text-muted-foreground">{{ t(mode.descriptionKey) }}</p>
          </button>
        </div>
      </CardContent>
    </Card>

    <!-- Color Theme Presets -->
    <Card>
      <CardHeader>
        <CardTitle class="text-base">{{ t('appearance.colorThemeTitle') }}</CardTitle>
        <CardDescription>
          {{ t('appearance.colorThemeDescription') }}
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
                <span class="text-sm font-medium">{{ t(`appearance.themes.${preset.id}.name`) }}</span>
                <Check v-if="appearance.theme === preset.id" class="size-4 shrink-0 text-primary" />
              </div>
              <p class="text-xs text-muted-foreground">{{ t(`appearance.themes.${preset.id}.description`) }}</p>
            </div>
          </button>
        </div>
      </CardContent>
    </Card>

    <!-- Corner Radius -->
    <Card>
      <CardHeader>
        <CardTitle class="text-base">{{ t('appearance.cornerRadiusTitle') }}</CardTitle>
        <CardDescription>
          {{ t('appearance.cornerRadiusDescription') }}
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
                <p class="text-sm font-medium">{{ t(`appearance.radius.${opt.id}`) }}</p>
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
        <CardTitle class="text-base">{{ t('appearance.livePreviewTitle') }}</CardTitle>
        <CardDescription>{{ t('appearance.livePreviewDescription') }}</CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="flex flex-wrap items-center gap-2">
          <Button size="sm">{{ t('appearance.previewPrimary') }}</Button>
          <Button size="sm" variant="secondary">{{ t('appearance.previewSecondary') }}</Button>
          <Button size="sm" variant="outline">{{ t('appearance.previewOutline') }}</Button>
          <Button size="sm" variant="destructive">{{ t('common.delete') }}</Button>
          <Badge>{{ t('appearance.previewBadgeRemux') }}</Badge>
          <Badge variant="secondary">{{ t('appearance.previewBadgeDv') }}</Badge>
          <Badge variant="outline">{{ t('appearance.previewBadgeMonitored') }}</Badge>
        </div>
        <div class="flex flex-wrap items-center gap-3">
          <Input :placeholder="t('appearance.previewSearchPlaceholder')" class="max-w-xs" readonly />
          <div class="flex items-center gap-2 rounded-lg border bg-background px-3 py-2 text-xs">
            <span class="size-2.5 rounded-full bg-primary" />
            <span class="font-medium">{{ t('appearance.previewActiveAccent') }}</span>
            <span class="text-muted-foreground">· {{ appearance.resolvedDark ? t('common.dark') : t('common.light') }}</span>
          </div>
        </div>
      </CardContent>
    </Card>
  </div>
</template>

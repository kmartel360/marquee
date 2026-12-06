import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { apiFetch } from '@/lib/api'
import {
  getRadiusValue,
  RADIUS_OPTIONS,
  THEME_PRESETS,
  type ColorMode,
  type RadiusPreset,
  type ThemeId,
} from '@/lib/themes'
import { useAuthStore, type AppearancePreferences, type UserPreferences } from '@/stores/auth'

export const APPEARANCE_STORAGE_KEY = 'marquee.appearance.v1'

function detectSystemDark(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return true
  }
  return window.matchMedia('(prefers-color-scheme: dark)').matches
}

export const useAppearanceStore = defineStore('appearance', () => {
  const colorMode = ref<ColorMode>('dark')
  const theme = ref<ThemeId>('neutral')
  const radius = ref<RadiusPreset>('compact')
  const systemPrefersDark = ref<boolean>(detectSystemDark())
  const initialized = ref(false)
  const saving = ref(false)
  const saveError = ref<string | null>(null)

  const resolvedDark = computed(() =>
    colorMode.value === 'system' ? systemPrefersDark.value : colorMode.value === 'dark',
  )

  function applyToDocument() {
    if (typeof document === 'undefined') return
    const root = document.documentElement
    root.classList.toggle('dark', resolvedDark.value)
    if (theme.value === 'neutral') {
      root.removeAttribute('data-theme')
    } else {
      root.setAttribute('data-theme', theme.value)
    }
    root.style.setProperty('--radius', getRadiusValue(radius.value))

    const meta = document.querySelector('meta[name="color-scheme"]')
    if (meta) {
      meta.setAttribute('content', resolvedDark.value ? 'dark' : 'light')
    }
  }

  function persistLocal() {
    try {
      localStorage.setItem(
        APPEARANCE_STORAGE_KEY,
        JSON.stringify({
          colorMode: colorMode.value,
          theme: theme.value,
          radius: radius.value,
        }),
      )
    } catch {
      // ignore storage errors
    }
  }

  async function persistRemote() {
    const auth = useAuthStore()
    if (!auth.user) return

    const appearancePayload: AppearancePreferences = {
      color_mode: colorMode.value,
      theme: theme.value,
      radius: radius.value,
    }
    if (auth.user.preferences) {
      auth.user.preferences.appearance = appearancePayload
    } else {
      auth.user.preferences = { appearance: appearancePayload }
    }

    saving.value = true
    saveError.value = null
    try {
      await apiFetch<UserPreferences>('/api/v1/auth/me/preferences', {
        method: 'PATCH',
        body: JSON.stringify({ appearance: appearancePayload }),
      })
    } catch {
      saveError.value = 'Could not sync appearance preferences to server.'
    } finally {
      saving.value = false
    }
  }

  function persist() {
    persistLocal()
    void persistRemote()
  }

  function syncFromServer(prefs?: AppearancePreferences | null) {
    colorMode.value =
      prefs?.color_mode === 'dark' || prefs?.color_mode === 'light' || prefs?.color_mode === 'system'
        ? prefs.color_mode
        : 'dark'
    theme.value = THEME_PRESETS.some((t) => t.id === prefs?.theme)
      ? (prefs!.theme as ThemeId)
      : 'neutral'
    radius.value = RADIUS_OPTIONS.some((r) => r.id === prefs?.radius)
      ? (prefs!.radius as RadiusPreset)
      : 'compact'
    persistLocal()
    applyToDocument()
  }

  function init() {
    if (initialized.value) return
    initialized.value = true

    try {
      const raw = localStorage.getItem(APPEARANCE_STORAGE_KEY)
      if (raw) {
        const parsed = JSON.parse(raw)
        if (parsed.colorMode === 'dark' || parsed.colorMode === 'light' || parsed.colorMode === 'system') {
          colorMode.value = parsed.colorMode
        }
        if (THEME_PRESETS.some((t) => t.id === parsed.theme)) {
          theme.value = parsed.theme
        }
        if (RADIUS_OPTIONS.some((r) => r.id === parsed.radius)) {
          radius.value = parsed.radius
        }
      }
    } catch {
      // ignore malformed storage
    }

    if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
      const mq = window.matchMedia('(prefers-color-scheme: dark)')
      systemPrefersDark.value = mq.matches
      mq.addEventListener?.('change', (ev) => {
        systemPrefersDark.value = ev.matches
        if (colorMode.value === 'system') applyToDocument()
      })
    }

    applyToDocument()
  }

  function setColorMode(next: ColorMode) {
    colorMode.value = next
    persist()
    applyToDocument()
  }

  function toggleColorMode() {
    setColorMode(resolvedDark.value ? 'light' : 'dark')
  }

  function setTheme(next: ThemeId) {
    theme.value = next
    persist()
    applyToDocument()
  }

  function setRadius(next: RadiusPreset) {
    radius.value = next
    persist()
    applyToDocument()
  }

  function resetDefaults() {
    colorMode.value = 'dark'
    theme.value = 'neutral'
    radius.value = 'compact'
    persist()
    applyToDocument()
  }

  return {
    colorMode,
    theme,
    radius,
    resolvedDark,
    initialized,
    saving,
    saveError,
    init,
    syncFromServer,
    applyToDocument,
    setColorMode,
    toggleColorMode,
    setTheme,
    setRadius,
    resetDefaults,
  }
})

import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import {
  DEFAULT_LOCALE,
  getLocaleDefinition,
  i18n,
  isSupportedLocale,
  loadAndApplyLocale,
  resolveBrowserLocale,
  type LocalePreference,
  type SupportedLocale,
} from '@/i18n'
import { apiFetch } from '@/lib/api'
import { useAuthStore, type UserPreferences } from '@/stores/auth'

export const LOCALE_STORAGE_KEY = 'marquee.locale.v1'

function parseStoredPreference(raw: string | null): LocalePreference | null {
  if (!raw) return null
  try {
    const parsed = JSON.parse(raw) as { locale?: unknown }
    if (typeof parsed.locale === 'string') {
      if (parsed.locale === 'auto' || isSupportedLocale(parsed.locale)) {
        return parsed.locale
      }
    }
  } catch {
    // ignore malformed storage
  }
  return null
}

function resolveEffectiveLocale(pref: LocalePreference): SupportedLocale {
  if (pref === 'auto') {
    const resolved = resolveBrowserLocale()
    return isSupportedLocale(resolved) ? resolved : DEFAULT_LOCALE
  }
  return isSupportedLocale(pref) ? pref : DEFAULT_LOCALE
}

export const useLocaleStore = defineStore('locale', () => {
  const preference = ref<LocalePreference>('auto')
  const activeLocale = ref<SupportedLocale>(DEFAULT_LOCALE)
  const initialized = ref(false)
  const loading = ref(false)
  const saving = ref(false)
  const saveError = ref<string | null>(null)

  const activeDefinition = computed(() => getLocaleDefinition(activeLocale.value))
  const direction = computed(() => activeDefinition.value.dir)

  function persistLocal() {
    try {
      localStorage.setItem(
        LOCALE_STORAGE_KEY,
        JSON.stringify({ locale: preference.value }),
      )
    } catch {
      // ignore storage errors
    }
  }

  let applySeq = 0

  async function applyPreference() {
    const seq = ++applySeq
    const target = resolveEffectiveLocale(preference.value)
    loading.value = true
    try {
      const applied = await loadAndApplyLocale(target)
      if (seq === applySeq) {
        activeLocale.value = applied
      }
    } finally {
      if (seq === applySeq) {
        loading.value = false
      }
    }
  }

  let remoteSyncInFlight = false
  let remoteSyncQueued = false

  async function persistRemote() {
    const auth = useAuthStore()
    if (!auth.user) return

    const applyLocalUser = (localeValue: LocalePreference) => {
      if (!auth.user) return
      if (auth.user.preferences) {
        auth.user.preferences.locale = localeValue
      } else {
        auth.user.preferences = { locale: localeValue }
      }
    }

    applyLocalUser(preference.value)

    if (remoteSyncInFlight) {
      remoteSyncQueued = true
      return
    }

    remoteSyncInFlight = true
    saving.value = true
    saveError.value = null
    try {
      do {
        remoteSyncQueued = false
        const localePayload = preference.value
        applyLocalUser(localePayload)
        await apiFetch<UserPreferences>('/api/v1/auth/me/preferences', {
          method: 'PATCH',
          body: JSON.stringify({ locale: localePayload }),
        })
      } while (remoteSyncQueued && auth.user)
    } catch {
      saveError.value = i18n.global.t('language.saveError')
    } finally {
      remoteSyncInFlight = false
      saving.value = false
    }
  }

  function init() {
    if (initialized.value) return
    initialized.value = true

    try {
      const stored = parseStoredPreference(localStorage.getItem(LOCALE_STORAGE_KEY))
      if (stored) {
        preference.value = stored
      }
    } catch {
      // ignore storage errors
    }

    void applyPreference()
  }

  async function setLocale(next: LocalePreference) {
    if (next !== 'auto' && !isSupportedLocale(next)) return
    preference.value = next
    persistLocal()
    await applyPreference()
    void persistRemote()
  }

  function syncFromServer(serverLocale?: string | null) {
    if (serverLocale === 'auto' || isSupportedLocale(serverLocale)) {
      preference.value = serverLocale
      persistLocal()
    }
    void applyPreference()
  }

  return {
    preference,
    activeLocale,
    activeDefinition,
    direction,
    initialized,
    loading,
    saving,
    saveError,
    init,
    setLocale,
    syncFromServer,
  }
})

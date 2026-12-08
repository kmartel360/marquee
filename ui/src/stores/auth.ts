import { defineStore } from 'pinia'
import { ref } from 'vue'
import { ApiError, apiFetch } from '@/lib/api'
import { useAppearanceStore } from '@/stores/appearance'
import { useLocaleStore } from '@/stores/locale'

export interface AppearancePreferences {
  color_mode?: string
  theme?: string
  radius?: string
}

export interface UserPreferences {
  appearance?: AppearancePreferences
  locale?: string
  dashboard?: unknown
}

export interface AuthProvidersStatus {
  oidc: { enabled: boolean; button_label: string }
  plex: { enabled: boolean }
  jellyfin: { enabled: boolean; server_type: 'jellyfin' | 'emby' }
  forward_auth: { enabled: boolean }
}

export interface AuthStatus {
  setup_required: boolean
  onboarding_completed: boolean
  local_login_enabled: boolean
  base_path: string
  read_only_mode?: boolean
  read_only_env_locked?: boolean
  recycle_bin_configured?: boolean
  providers?: AuthProvidersStatus
}

export interface AuthUser {
  id: string
  username: string
  email: string | null
  roles: string[]
  permissions: string[]
  auth_method: 'session' | 'api_key' | 'forward_auth'
  preferences?: UserPreferences
}

export interface PlexPin {
  pin_id: number
  code: string
  auth_url: string
}

export const useAuthStore = defineStore('auth', () => {
  const initialized = ref(false)
  const setupRequired = ref(false)
  const onboardingCompleted = ref(true)
  const localLoginEnabled = ref(true)
  const readOnlyMode = ref(false)
  const readOnlyEnvLocked = ref(false)
  const recycleBinConfigured = ref(false)
  const providers = ref<AuthProvidersStatus>({
    oidc: { enabled: false, button_label: 'Sign in with SSO' },
    plex: { enabled: false },
    jellyfin: { enabled: false, server_type: 'jellyfin' },
    forward_auth: { enabled: false },
  })
  const user = ref<AuthUser | null>(null)

  function applyUser(next: AuthUser | null) {
    user.value = next
    if (next) {
      useAppearanceStore().syncFromServer(next.preferences?.appearance)
      useLocaleStore().syncFromServer(next.preferences?.locale)
    }
  }

  async function refreshStatus() {
    const status = await apiFetch<AuthStatus>('/api/v1/auth/status')
    setupRequired.value = status.setup_required
    onboardingCompleted.value = status.onboarding_completed ?? !status.setup_required
    localLoginEnabled.value = status.local_login_enabled
    readOnlyMode.value = Boolean(status.read_only_mode)
    readOnlyEnvLocked.value = Boolean(status.read_only_env_locked)
    recycleBinConfigured.value = Boolean(status.recycle_bin_configured)
    if (status.providers) {
      providers.value = status.providers
    }
    return status
  }

  async function bootstrap() {
    const status = await refreshStatus()

    if (!status.setup_required) {
      try {
        applyUser(await apiFetch<AuthUser>('/api/v1/auth/me'))
      } catch (err) {
        if (err instanceof ApiError && (err.status === 401 || err.status === 403)) {
          applyUser(null)
        } else {
          throw err
        }
      }
    } else {
      applyUser(null)
    }
    initialized.value = true
  }

  async function setup(
    username: string,
    email: string,
    password: string,
    mode: 'quick' | 'full' = 'quick',
  ) {
    const created = await apiFetch<AuthUser>('/api/v1/auth/setup', {
      method: 'POST',
      body: JSON.stringify({
        username,
        email: email.trim() || null,
        password,
        mode,
      }),
    })
    setupRequired.value = false
    onboardingCompleted.value = false
    applyUser(created)
    return created
  }

  function setOnboardingCompleted(completed: boolean) {
    onboardingCompleted.value = completed
  }

  function setSafetyState(next: {
    readOnlyMode?: boolean
    readOnlyEnvLocked?: boolean
    recycleBinConfigured?: boolean
  }) {
    if (next.readOnlyMode !== undefined) readOnlyMode.value = next.readOnlyMode
    if (next.readOnlyEnvLocked !== undefined) readOnlyEnvLocked.value = next.readOnlyEnvLocked
    if (next.recycleBinConfigured !== undefined) recycleBinConfigured.value = next.recycleBinConfigured
  }

  async function login(username: string, password: string) {
    const loggedIn = await apiFetch<AuthUser>('/api/v1/auth/login', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
    })
    applyUser(loggedIn)
    return loggedIn
  }

  async function loginJellyfin(username: string, password: string) {
    const loggedIn = await apiFetch<AuthUser>('/api/v1/auth/jellyfin/login', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
    })
    applyUser(loggedIn)
    return loggedIn
  }

  async function createPlexPin(): Promise<PlexPin> {
    return apiFetch<PlexPin>('/api/v1/auth/plex/pin', { method: 'POST' })
  }

  async function pollPlexPin(pinId: number, code?: string): Promise<boolean> {
    const res = await apiFetch<{ pending: boolean; user?: AuthUser }>('/api/v1/auth/plex/callback', {
      method: 'POST',
      body: JSON.stringify(code ? { pin_id: pinId, code } : { pin_id: pinId }),
    })
    if (!res.pending && res.user) {
      applyUser(res.user)
      return true
    }
    return false
  }

  function hasPermission(permission: string): boolean {
    const perms = user.value?.permissions ?? []
    return perms.includes('*') || perms.includes(permission)
  }

  async function logout() {
    await apiFetch<void>('/api/v1/auth/logout', { method: 'POST' })
    applyUser(null)
  }

  return {
    initialized,
    setupRequired,
    onboardingCompleted,
    localLoginEnabled,
    readOnlyMode,
    readOnlyEnvLocked,
    recycleBinConfigured,
    providers,
    user,
    hasPermission,
    refreshStatus,
    bootstrap,
    setup,
    setOnboardingCompleted,
    setSafetyState,
    login,
    loginJellyfin,
    createPlexPin,
    pollPlexPin,
    logout,
  }
})

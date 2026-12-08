import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  LAST_SETTINGS_PATH_KEY,
  recordLastSettingsPath,
  resolveSettingsEntryPath,
} from './settingsNav'

function createMemoryStorage() {
  const map = new Map<string, string>()
  return {
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => {
      map.set(k, v)
    },
    removeItem: (k: string) => {
      map.delete(k)
    },
    clear: () => {
      map.clear()
    },
  }
}

describe('settingsNav entry resolution', () => {
  beforeEach(() => {
    vi.stubGlobal('localStorage', createMemoryStorage())
  })

  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('defaults to /settings/libraries for admins when no history is stored', () => {
    expect(resolveSettingsEntryPath((p) => p === 'system.settings')).toBe('/settings/libraries')
  })

  it('remembers the last visited settings page and returns to it', () => {
    recordLastSettingsPath('/settings/quality')
    expect(localStorage.getItem(LAST_SETTINGS_PATH_KEY)).toBe('/settings/quality')
    expect(resolveSettingsEntryPath((p) => p === 'system.settings')).toBe('/settings/quality')
  })

  it('ignores invalid paths and respects RBAC permissions on saved paths', () => {
    recordLastSettingsPath('/settings/does-not-exist')
    expect(localStorage.getItem(LAST_SETTINGS_PATH_KEY)).toBeNull()

    recordLastSettingsPath('/settings/quality')
    // User without system.settings should fall back to IAM or Security
    expect(resolveSettingsEntryPath((p) => p === 'system.users')).toBe('/settings/iam')
    expect(resolveSettingsEntryPath(() => false)).toBe('/settings/security')
  })
})

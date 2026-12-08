<script setup lang="ts">
import {
  CircleCheck,
  Copy,
  Eye,
  EyeOff,
  Pencil,
  Plus,
  RefreshCw,
  Shield,
  Trash2,
  Users,
  X,
} from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { formatApiError } from '@/i18n/errors'
import { apiFetch } from '@/lib/api'

const { t } = useI18n()

type IamTabId = 'users' | 'roles'

interface UserPolicyOverrides {
  grant_permissions: string[]
  deny_permissions: string[]
}

interface UserItem {
  id: string
  username: string
  email: string | null
  disabled: boolean
  roles: string[]
  policy_overrides: UserPolicyOverrides | null
  created_at: string
}

interface RoleItem {
  id: string
  name: string
  description: string
  is_system: boolean
  is_builtin: boolean
  permissions: string[]
}

type PermissionGroupKey = 'library' | 'downloads' | 'system'

interface PermissionMeta {
  key: string
  label: string
  description: string
  group: PermissionGroupKey
}

const permissionMetaMap = computed<Record<string, PermissionMeta>>(() => ({
  'library.view': {
    key: 'library.view',
    label: t('settingsIam.permissions.libraryViewLabel'),
    description: t('settingsIam.permissions.libraryViewDesc'),
    group: 'library',
  },
  'library.manage': {
    key: 'library.manage',
    label: t('settingsIam.permissions.libraryManageLabel'),
    description: t('settingsIam.permissions.libraryManageDesc'),
    group: 'library',
  },
  'library.delete': {
    key: 'library.delete',
    label: t('settingsIam.permissions.libraryDeleteLabel'),
    description: t('settingsIam.permissions.libraryDeleteDesc'),
    group: 'library',
  },
  'calendar.view': {
    key: 'calendar.view',
    label: t('settingsIam.permissions.calendarViewLabel'),
    description: t('settingsIam.permissions.calendarViewDesc'),
    group: 'library',
  },
  'queue.view': {
    key: 'queue.view',
    label: t('settingsIam.permissions.queueViewLabel'),
    description: t('settingsIam.permissions.queueViewDesc'),
    group: 'downloads',
  },
  'queue.manage': {
    key: 'queue.manage',
    label: t('settingsIam.permissions.queueManageLabel'),
    description: t('settingsIam.permissions.queueManageDesc'),
    group: 'downloads',
  },
  'system.settings': {
    key: 'system.settings',
    label: t('settingsIam.permissions.systemSettingsLabel'),
    description: t('settingsIam.permissions.systemSettingsDesc'),
    group: 'system',
  },
  'system.users': {
    key: 'system.users',
    label: t('settingsIam.permissions.systemUsersLabel'),
    description: t('settingsIam.permissions.systemUsersDesc'),
    group: 'system',
  },
  'system.audit': {
    key: 'system.audit',
    label: t('settingsIam.permissions.systemAuditLabel'),
    description: t('settingsIam.permissions.systemAuditDesc'),
    group: 'system',
  },
}))

const PERMISSION_GROUP_ORDER: PermissionGroupKey[] = ['library', 'downloads', 'system']

const activeTab = ref<IamTabId>('users')
const loading = ref(true)
const loadedOnce = ref(false)
const users = ref<UserItem[]>([])
const roles = ref<RoleItem[]>([])
const allPermissions = ref<string[]>([])
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

const newUsername = ref('')
const newEmail = ref('')
const newPassword = ref('')
const showNewPassword = ref(false)
const newRole = ref('User')
const creatingUser = ref(false)

const cloneName = ref('')
const cloneFrom = ref('User')
const cloningRole = ref(false)

// Inline delete confirmations
const confirmDeleteUserId = ref<string | null>(null)
const confirmDeleteRoleId = ref<string | null>(null)

// User Access & Account Modal
const editingUser = ref<UserItem | null>(null)
const draftUserEmail = ref('')
const draftUserNewPassword = ref('')
const showDraftPassword = ref(false)
const draftUserRoles = ref<string[]>([])
const draftGrantPerms = ref<string[]>([])
const draftDenyPerms = ref<string[]>([])
const savingUser = ref(false)

// Role Edit Modal
const editingRole = ref<RoleItem | null>(null)
const draftRoleDescription = ref('')
const draftRolePerms = ref<string[]>([])
const savingRole = ref(false)

const tabs = computed<PageTabItem<IamTabId>[]>(() => [
  { id: 'users', label: t('settingsIam.tabUsers'), icon: Users, count: users.value.length },
  { id: 'roles', label: t('settingsIam.tabRoles'), icon: Shield, count: roles.value.length },
])

const groupedPermissions = computed(() => {
  const groups = new Map<PermissionGroupKey, PermissionMeta[]>()
  for (const g of PERMISSION_GROUP_ORDER) {
    groups.set(g, [])
  }
  const metaMap = permissionMetaMap.value
  for (const key of allPermissions.value) {
    const meta: PermissionMeta = metaMap[key] ?? {
      key,
      label: key,
      description: '',
      group: 'system',
    }
    const list = groups.get(meta.group) ?? []
    list.push(meta)
    groups.set(meta.group, list)
  }
  return Array.from(groups.entries())
    .filter(([, items]) => items.length > 0)
    .map(([groupKey, items]) => ({ group: t(`settingsIam.groups.${groupKey}`), items }))
})

const editingUserIsSystemAdmin = computed(() => draftUserRoles.value.includes('Admin'))

function permissionLabel(key: string): string {
  if (key === '*') return t('settingsIam.permissions.all')
  return permissionMetaMap.value[key]?.label ?? key
}

function flash(msg: string) {
  notice.value = msg
  error.value = null
  setTimeout(() => {
    if (notice.value === msg) notice.value = null
  }, 4000)
}

async function load() {
  loading.value = true
  error.value = null
  try {
    const [u, r] = await Promise.all([
      apiFetch<UserItem[]>('/api/v1/iam/users'),
      apiFetch<{ roles: RoleItem[]; all_permissions: string[] }>('/api/v1/iam/roles'),
    ])
    users.value = u
    roles.value = r.roles
    allPermissions.value = r.all_permissions
    loadedOnce.value = true
  } catch (err) {
    error.value = formatApiError(err, t('settingsIam.loadFailed'))
  } finally {
    loading.value = false
  }
}

onMounted(load)

async function createUser() {
  error.value = null
  notice.value = null
  creatingUser.value = true
  try {
    await apiFetch('/api/v1/iam/users', {
      method: 'POST',
      body: JSON.stringify({
        username: newUsername.value,
        email: newEmail.value.trim() || null,
        password: newPassword.value,
        role_names: [newRole.value],
      }),
    })
    newUsername.value = ''
    newEmail.value = ''
    newPassword.value = ''
    showNewPassword.value = false
    flash(t('settingsIam.userCreated'))
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIam.createUserFailed'))
  } finally {
    creatingUser.value = false
  }
}

function openUserModal(user: UserItem) {
  error.value = null
  notice.value = null
  confirmDeleteUserId.value = null
  editingUser.value = user
  draftUserEmail.value = user.email ?? ''
  draftUserNewPassword.value = ''
  showDraftPassword.value = false
  draftUserRoles.value = [...user.roles]
  draftGrantPerms.value = [...(user.policy_overrides?.grant_permissions ?? [])]
  draftDenyPerms.value = [...(user.policy_overrides?.deny_permissions ?? [])]
}

function closeUserModal() {
  editingUser.value = null
  draftUserNewPassword.value = ''
  showDraftPassword.value = false
}

function toggleDraftUserRole(roleName: string) {
  const idx = draftUserRoles.value.indexOf(roleName)
  if (idx >= 0) {
    if (draftUserRoles.value.length <= 1) return
    draftUserRoles.value.splice(idx, 1)
  } else {
    draftUserRoles.value.push(roleName)
  }
}

function getOverrideState(perm: string): 'inherit' | 'grant' | 'deny' {
  if (draftGrantPerms.value.includes(perm)) return 'grant'
  if (draftDenyPerms.value.includes(perm)) return 'deny'
  return 'inherit'
}

function setOverrideState(perm: string, state: 'inherit' | 'grant' | 'deny') {
  draftGrantPerms.value = draftGrantPerms.value.filter((p) => p !== perm)
  draftDenyPerms.value = draftDenyPerms.value.filter((p) => p !== perm)
  if (state === 'grant') {
    draftGrantPerms.value.push(perm)
  } else if (state === 'deny') {
    draftDenyPerms.value.push(perm)
  }
}

async function saveUserAccess() {
  if (!editingUser.value || draftUserRoles.value.length === 0) return
  error.value = null
  notice.value = null
  savingUser.value = true
  try {
    const hasOverrides = draftGrantPerms.value.length > 0 || draftDenyPerms.value.length > 0
    const payload: Record<string, unknown> = {
      role_names: draftUserRoles.value,
      policy_overrides: hasOverrides
        ? {
            grant_permissions: draftGrantPerms.value,
            deny_permissions: draftDenyPerms.value,
          }
        : null,
    }
    const trimmedEmail = draftUserEmail.value.trim()
    if (trimmedEmail !== (editingUser.value.email ?? '')) {
      payload.email = trimmedEmail
    }
    if (draftUserNewPassword.value.length > 0) {
      payload.new_password = draftUserNewPassword.value
    }

    await apiFetch(`/api/v1/iam/users/${editingUser.value.id}`, {
      method: 'PATCH',
      body: JSON.stringify(payload),
    })
    const username = editingUser.value.username
    const resetPw = draftUserNewPassword.value.length > 0
    closeUserModal()
    flash(
      resetPw
        ? t('settingsIam.userUpdatedWithReset', { username })
        : t('settingsIam.userUpdated', { username }),
    )
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIam.updateUserFailed'))
  } finally {
    savingUser.value = false
  }
}

async function toggleUserDisabled(user: UserItem) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/iam/users/${user.id}`, {
      method: 'PATCH',
      body: JSON.stringify({ disabled: !user.disabled }),
    })
    flash(
      user.disabled
        ? t('settingsIam.userEnabled', { username: user.username })
        : t('settingsIam.userDisabled', { username: user.username }),
    )
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIam.toggleUserFailed'))
  }
}

async function removeUser(user: UserItem) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/iam/users/${user.id}`, { method: 'DELETE' })
    confirmDeleteUserId.value = null
    flash(t('settingsIam.userDeleted', { username: user.username }))
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIam.deleteUserFailed'))
  }
}

async function cloneRole() {
  error.value = null
  notice.value = null
  const source = roles.value.find((r) => r.name === cloneFrom.value)
  if (!source || !cloneName.value.trim()) return
  cloningRole.value = true
  try {
    await apiFetch('/api/v1/iam/roles', {
      method: 'POST',
      body: JSON.stringify({
        name: cloneName.value.trim(),
        description: t('settingsIam.clonedFromDesc', { name: source.name }),
        permissions: source.permissions.includes('*') ? allPermissions.value : source.permissions,
      }),
    })
    cloneName.value = ''
    flash(t('settingsIam.roleCreated'))
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIam.cloneRoleFailed'))
  } finally {
    cloningRole.value = false
  }
}

function openRoleModal(role: RoleItem) {
  if (role.is_system) return
  error.value = null
  notice.value = null
  confirmDeleteRoleId.value = null
  editingRole.value = role
  draftRoleDescription.value = role.description
  draftRolePerms.value = role.permissions.includes('*')
    ? [...allPermissions.value]
    : [...role.permissions]
}

function closeRoleModal() {
  editingRole.value = null
}

function toggleDraftRolePerm(perm: string) {
  const idx = draftRolePerms.value.indexOf(perm)
  if (idx >= 0) {
    draftRolePerms.value.splice(idx, 1)
  } else {
    draftRolePerms.value.push(perm)
  }
}

async function saveRoleEdit() {
  if (!editingRole.value) return
  error.value = null
  notice.value = null
  savingRole.value = true
  try {
    await apiFetch(`/api/v1/iam/roles/${editingRole.value.id}`, {
      method: 'PATCH',
      body: JSON.stringify({
        description: draftRoleDescription.value,
        permissions: draftRolePerms.value,
      }),
    })
    const roleName = editingRole.value.name
    closeRoleModal()
    flash(t('settingsIam.roleUpdated', { name: roleName }))
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIam.updateRoleFailed'))
  } finally {
    savingRole.value = false
  }
}

async function deleteRole(role: RoleItem) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/iam/roles/${role.id}`, { method: 'DELETE' })
    confirmDeleteRoleId.value = null
    flash(t('settingsIam.roleDeleted', { name: role.name }))
    await load()
  } catch (err) {
    error.value = formatApiError(err, t('settingsIam.deleteRoleFailed'))
  }
}

function overrideCount(user: UserItem): number {
  const grants = user.policy_overrides?.grant_permissions?.length ?? 0
  const denies = user.policy_overrides?.deny_permissions?.length ?? 0
  return grants + denies
}
</script>

<template>
  <div class="space-y-4">
    <!-- Loading / initial error states -->
    <div
      v-if="loading && !loadedOnce"
      class="flex items-center gap-2 rounded-lg border bg-card p-6 text-sm text-muted-foreground"
    >
      <RefreshCw class="size-4 animate-spin" />
      {{ t('settingsIam.loading') }}
    </div>

    <div
      v-else-if="!loadedOnce && error"
      class="flex flex-col gap-3 rounded-lg border border-destructive/40 bg-destructive/10 p-4 text-sm text-destructive sm:flex-row sm:items-center sm:justify-between"
    >
      <span>{{ error }}</span>
      <Button size="sm" variant="outline" class="h-10 shrink-0 sm:h-8" @click="load">
        <RefreshCw class="size-3.5" />
        {{ t('settingsIam.retry') }}
      </Button>
    </div>

    <template v-if="loadedOnce">
      <PageTabs v-model="activeTab" :tabs="tabs" :aria-label="t('settingsIam.tabsAria')" />

      <div
        v-if="error"
        class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
      >
        {{ error }}
      </div>
      <div
        v-if="notice"
        class="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-700 dark:text-emerald-300"
      >
        <CircleCheck class="size-4 shrink-0" />
        {{ notice }}
      </div>

      <!-- TAB 1: Users -->
      <Card v-if="activeTab === 'users'">
        <CardHeader class="p-4 sm:p-6">
          <CardTitle class="flex items-center gap-2 text-base">
            <Users class="size-4 text-muted-foreground" />
            {{ t('settingsIam.usersTitle') }}
          </CardTitle>
          <CardDescription>
            {{ t('settingsIam.usersDesc') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
          <!-- Mobile stacked cards -->
          <div class="space-y-3 md:hidden">
            <div
              v-for="u in users"
              :key="u.id"
              class="space-y-2.5 rounded-lg border bg-background/50 p-3"
            >
              <div class="flex items-start justify-between gap-2">
                <div class="min-w-0 flex-1">
                  <div class="truncate font-medium">{{ u.username }}</div>
                  <div v-if="u.email" class="break-all text-xs text-muted-foreground">{{ u.email }}</div>
                </div>
                <Badge
                  :variant="u.disabled ? 'destructive' : 'secondary'"
                  class="shrink-0 text-[10px]"
                  :class="u.disabled ? '' : 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400'"
                >
                  {{ u.disabled ? t('settingsIam.statusDisabled') : t('settingsIam.statusActive') }}
                </Badge>
              </div>
              <div class="flex flex-wrap gap-1.5">
                <Badge v-for="r in u.roles" :key="r" variant="secondary" class="text-xs">
                  {{ r }}
                </Badge>
                <Badge v-if="overrideCount(u) > 0" variant="outline" class="text-xs">
                  {{ t('settingsIam.overrideCount', { count: overrideCount(u) }) }}
                </Badge>
              </div>
              <div v-if="confirmDeleteUserId === u.id" class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-destructive/40 bg-destructive/10 p-2 text-xs">
                <span class="font-medium text-destructive">{{ t('settingsIam.deleteUserConfirm', { username: u.username }) }}</span>
                <div class="flex gap-2">
                  <Button size="sm" variant="ghost" class="h-9" @click="confirmDeleteUserId = null">
                    {{ t('common.cancel') }}
                  </Button>
                  <Button size="sm" variant="destructive" class="h-9" @click="removeUser(u)">
                    {{ t('settingsIam.confirmDelete') }}
                  </Button>
                </div>
              </div>
              <div v-else class="flex flex-wrap items-center gap-2 pt-1">
                <Button size="sm" variant="outline" class="h-10" @click="openUserModal(u)">
                  <Shield class="size-3.5" />
                  {{ t('settingsIam.manage') }}
                </Button>
                <Button size="sm" variant="outline" class="h-10" @click="toggleUserDisabled(u)">
                  {{ u.disabled ? t('settingsIam.enable') : t('settingsIam.disable') }}
                </Button>
                <Button
                  size="icon"
                  variant="ghost"
                  class="size-10"
                  :aria-label="t('settingsIam.deleteUserAria', { username: u.username })"
                  @click="confirmDeleteUserId = u.id"
                >
                  <Trash2 class="size-4 text-destructive" />
                </Button>
              </div>
            </div>
          </div>

          <!-- Desktop table -->
          <div class="hidden overflow-x-auto md:block">
            <table class="w-full text-sm">
              <thead>
                <tr class="border-b text-left text-xs text-muted-foreground">
                  <th class="pb-2 pr-3">{{ t('settingsIam.colUser') }}</th>
                  <th class="pb-2 pr-3">{{ t('settingsIam.colRolesOverrides') }}</th>
                  <th class="pb-2 pr-3">{{ t('settingsIam.colStatus') }}</th>
                  <th class="pb-2 text-right">{{ t('settingsIam.colActions') }}</th>
                </tr>
              </thead>
              <tbody class="divide-y">
                <tr v-for="u in users" :key="u.id">
                  <td class="py-2.5 pr-3">
                    <div class="font-medium">{{ u.username }}</div>
                    <div v-if="u.email" class="text-xs text-muted-foreground">{{ u.email }}</div>
                  </td>
                  <td class="py-2.5 pr-3">
                    <div class="flex flex-wrap items-center gap-1.5">
                      <Badge v-for="r in u.roles" :key="r" variant="secondary" class="text-xs">
                        {{ r }}
                      </Badge>
                      <Badge v-if="overrideCount(u) > 0" variant="outline" class="text-xs">
                        {{ t('settingsIam.overrideCount', { count: overrideCount(u) }) }}
                      </Badge>
                    </div>
                  </td>
                  <td class="py-2.5 pr-3">
                    <Badge
                      :variant="u.disabled ? 'destructive' : 'secondary'"
                      class="text-xs"
                      :class="u.disabled ? '' : 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400'"
                    >
                      {{ u.disabled ? t('settingsIam.statusDisabled') : t('settingsIam.statusActive') }}
                    </Badge>
                  </td>
                  <td class="py-2.5 text-right whitespace-nowrap">
                    <div v-if="confirmDeleteUserId === u.id" class="inline-flex items-center gap-2">
                      <span class="text-xs font-medium text-destructive">{{ t('settingsIam.deleteShortConfirm') }}</span>
                      <Button size="sm" variant="ghost" @click="confirmDeleteUserId = null">{{ t('common.cancel') }}</Button>
                      <Button size="sm" variant="destructive" @click="removeUser(u)">{{ t('settingsIam.confirm') }}</Button>
                    </div>
                    <div v-else class="inline-flex items-center gap-2">
                      <Button size="sm" variant="outline" @click="openUserModal(u)">
                        <Shield class="size-3.5" />
                        {{ t('settingsIam.manage') }}
                      </Button>
                      <Button size="sm" variant="outline" @click="toggleUserDisabled(u)">
                        {{ u.disabled ? t('settingsIam.enable') : t('settingsIam.disable') }}
                      </Button>
                      <Button
                        size="icon"
                        variant="ghost"
                        class="size-8"
                        :aria-label="t('settingsIam.deleteUserAria', { username: u.username })"
                        @click="confirmDeleteUserId = u.id"
                      >
                        <Trash2 class="size-3.5 text-destructive" />
                      </Button>
                    </div>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>

          <form
            class="grid grid-cols-1 gap-3 border-t pt-4 sm:grid-cols-2 lg:grid-cols-5"
            @submit.prevent="createUser"
          >
            <Input
              v-model="newUsername"
              :placeholder="t('settingsIam.usernamePlaceholder')"
              class="text-base sm:text-sm"
              required
            />
            <Input
              v-model="newEmail"
              type="email"
              :placeholder="t('settingsIam.emailPlaceholder')"
              class="text-base sm:text-sm"
            />
            <div class="relative">
              <Input
                v-model="newPassword"
                :type="showNewPassword ? 'text' : 'password'"
                :placeholder="t('settingsIam.passwordPlaceholder')"
                class="pr-10 text-base sm:text-sm"
                minlength="8"
                required
              />
              <button
                type="button"
                class="absolute inset-y-0 right-0 flex w-10 items-center justify-center text-muted-foreground hover:text-foreground cursor-pointer"
                :aria-label="showNewPassword ? t('settingsIam.hidePasswordAria') : t('settingsIam.showPasswordAria')"
                @click="showNewPassword = !showNewPassword"
              >
                <EyeOff v-if="showNewPassword" class="size-4" />
                <Eye v-else class="size-4" />
              </button>
            </div>
            <select
              v-model="newRole"
              :aria-label="t('settingsIam.newRoleAria')"
              class="h-10 rounded-md border border-input bg-background px-2 text-base sm:h-9 sm:text-sm"
            >
              <option v-for="r in roles" :key="r.id" :value="r.name">{{ r.name }}</option>
            </select>
            <Button type="submit" size="sm" class="h-10 sm:h-9" :disabled="creatingUser">
              <Plus class="size-3.5" />
              {{ creatingUser ? t('settingsIam.adding') : t('settingsIam.addUser') }}
            </Button>
          </form>
        </CardContent>
      </Card>

      <!-- TAB 2: Roles & Permissions -->
      <Card v-else-if="activeTab === 'roles'">
        <CardHeader class="p-4 sm:p-6">
          <CardTitle class="flex items-center gap-2 text-base">
            <Shield class="size-4 text-muted-foreground" />
            {{ t('settingsIam.rolesTitle') }}
          </CardTitle>
          <CardDescription>
            {{ t('settingsIam.rolesDesc') }}
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div v-for="r in roles" :key="r.id" class="space-y-2 rounded-lg border bg-background/50 p-3">
              <div class="flex items-center justify-between gap-2">
                <div class="flex min-w-0 flex-wrap items-center gap-2">
                  <span class="truncate font-medium">{{ r.name }}</span>
                  <Badge v-if="r.is_system" variant="secondary" class="text-[10px]">{{ t('settingsIam.lockedBadge') }}</Badge>
                  <Badge v-else-if="r.is_builtin" variant="outline" class="text-[10px]">{{ t('settingsIam.builtinBadge') }}</Badge>
                </div>
                <div v-if="confirmDeleteRoleId === r.id" class="flex items-center gap-1.5 shrink-0">
                  <Button size="sm" variant="ghost" class="h-8" @click="confirmDeleteRoleId = null">
                    {{ t('common.cancel') }}
                  </Button>
                  <Button size="sm" variant="destructive" class="h-8" @click="deleteRole(r)">
                    {{ t('common.delete') }}
                  </Button>
                </div>
                <div v-else class="flex shrink-0 items-center gap-1">
                  <Button
                    v-if="!r.is_system"
                    size="sm"
                    variant="ghost"
                    class="h-10 sm:h-8"
                    :aria-label="t('settingsIam.editRoleAria', { name: r.name })"
                    @click="openRoleModal(r)"
                  >
                    <Pencil class="size-3.5" />
                    <span class="sr-only sm:not-sr-only">{{ t('common.edit') }}</span>
                  </Button>
                  <Button
                    v-if="!r.is_builtin"
                    size="icon"
                    variant="ghost"
                    class="size-10 sm:size-8"
                    :aria-label="t('settingsIam.deleteRoleAria', { name: r.name })"
                    @click="confirmDeleteRoleId = r.id"
                  >
                    <Trash2 class="size-3.5 text-destructive" />
                  </Button>
                </div>
              </div>
              <p class="text-xs text-muted-foreground">{{ r.description }}</p>
              <div class="flex flex-wrap gap-1">
                <Badge
                  v-for="p in r.permissions"
                  :key="p"
                  variant="outline"
                  class="text-[10px]"
                  :title="p"
                >
                  {{ permissionLabel(p) }}
                </Badge>
              </div>
            </div>
          </div>

          <form class="flex flex-wrap items-end gap-3 border-t pt-4" @submit.prevent="cloneRole">
            <div class="min-w-[180px] flex-1 space-y-1">
              <Label for="clone-role-name">{{ t('settingsIam.cloneRoleNameLabel') }}</Label>
              <Input
                id="clone-role-name"
                v-model="cloneName"
                :placeholder="t('settingsIam.cloneRoleNamePlaceholder')"
                class="text-base sm:text-sm"
                required
              />
            </div>
            <div class="min-w-[160px] space-y-1">
              <Label for="clone-role-from">{{ t('settingsIam.cloneFromLabel') }}</Label>
              <select
                id="clone-role-from"
                v-model="cloneFrom"
                class="flex h-10 w-full rounded-md border border-input bg-background px-3 text-base sm:h-9 sm:text-sm"
              >
                <option v-for="r in roles" :key="r.id" :value="r.name">{{ r.name }}</option>
              </select>
            </div>
            <Button type="submit" size="sm" class="h-10 sm:h-9" :disabled="cloningRole">
              <Copy class="size-3.5" />
              {{ cloningRole ? t('settingsIam.cloning') : t('settingsIam.cloneRole') }}
            </Button>
          </form>
        </CardContent>
      </Card>
    </template>

    <!-- Manage User Modal -->
    <div
      v-if="editingUser"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
    >
      <div class="flex max-h-[90dvh] w-full max-w-xl flex-col rounded-lg border bg-card shadow-lg">
        <div class="flex shrink-0 items-center justify-between gap-2 border-b px-4 py-3">
          <div class="min-w-0">
            <h3 class="truncate font-semibold">{{ t('settingsIam.manageUserTitle', { username: editingUser.username }) }}</h3>
            <p class="text-xs text-muted-foreground">
              {{ t('settingsIam.manageUserDesc') }}
            </p>
          </div>
          <Button size="icon" variant="ghost" class="size-10 sm:size-8" :aria-label="t('settingsIam.closeModalAria')" @click="closeUserModal">
            <X class="size-4" />
          </Button>
        </div>

        <div class="min-h-0 flex-1 space-y-5 overflow-y-auto p-4">
          <!-- Account Details (Email & Password Reset) -->
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="edit-user-email">{{ t('settingsIam.emailLabel') }}</Label>
              <Input
                id="edit-user-email"
                v-model="draftUserEmail"
                type="email"
                placeholder="user@example.com"
                class="text-base sm:text-sm"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="edit-user-password">{{ t('settingsIam.resetPasswordLabel') }}</Label>
              <div class="relative">
                <Input
                  id="edit-user-password"
                  v-model="draftUserNewPassword"
                  :type="showDraftPassword ? 'text' : 'password'"
                  :placeholder="t('settingsIam.resetPasswordPlaceholder')"
                  class="pr-10 text-base sm:text-sm"
                />
                <button
                  type="button"
                  class="absolute inset-y-0 right-0 flex w-10 items-center justify-center text-muted-foreground hover:text-foreground cursor-pointer"
                  :aria-label="showDraftPassword ? t('settingsIam.hidePasswordAria') : t('settingsIam.showPasswordAria')"
                  @click="showDraftPassword = !showDraftPassword"
                >
                  <EyeOff v-if="showDraftPassword" class="size-4" />
                  <Eye v-else class="size-4" />
                </button>
              </div>
              <p class="text-[11px] text-muted-foreground">
                {{ t('settingsIam.resetPasswordHint') }}
              </p>
            </div>
          </div>

          <!-- Assigned Roles -->
          <div class="space-y-2 border-t pt-4">
            <Label>{{ t('settingsIam.assignedRolesLabel') }}</Label>
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <label
                v-for="r in roles"
                :key="r.id"
                class="flex min-h-10 cursor-pointer items-center gap-2.5 rounded-md border px-3 py-2 text-sm hover:bg-muted/40"
              >
                <input
                  type="checkbox"
                  class="size-4 accent-primary"
                  :checked="draftUserRoles.includes(r.name)"
                  :disabled="draftUserRoles.includes(r.name) && draftUserRoles.length <= 1"
                  @change="toggleDraftUserRole(r.name)"
                />
                <span class="truncate font-medium">{{ r.name }}</span>
              </label>
            </div>
          </div>

          <!-- Per-User Permission Overrides -->
          <div class="space-y-3 border-t pt-4">
            <div class="space-y-0.5">
              <Label>{{ t('settingsIam.overridesLabel') }}</Label>
              <p class="text-xs text-muted-foreground">
                {{ t('settingsIam.overridesDesc') }}
                <span v-if="editingUserIsSystemAdmin">
                  {{ t('settingsIam.overridesAdminNote') }}
                </span>
              </p>
            </div>
            <div v-for="section in groupedPermissions" :key="section.group" class="space-y-1.5">
              <div class="text-xs font-medium text-muted-foreground">{{ section.group }}</div>
              <div class="divide-y rounded-md border">
                <div
                  v-for="perm in section.items"
                  :key="perm.key"
                  class="flex flex-wrap items-center justify-between gap-2 px-3 py-2"
                >
                  <div class="min-w-0 flex-1">
                    <div class="text-xs font-medium">{{ perm.label }}</div>
                    <code class="font-mono text-[11px] text-muted-foreground">{{ perm.key }}</code>
                  </div>
                  <select
                    :value="getOverrideState(perm.key)"
                    :aria-label="t('settingsIam.overrideAria', { key: perm.key })"
                    class="h-10 rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-xs"
                    @change="setOverrideState(perm.key, ($event.target as HTMLSelectElement).value as 'inherit' | 'grant' | 'deny')"
                  >
                    <option value="inherit">{{ t('settingsIam.overrideInherit') }}</option>
                    <option value="grant">{{ t('settingsIam.overrideGrant') }}</option>
                    <option value="deny" :disabled="editingUserIsSystemAdmin">{{ t('settingsIam.overrideDeny') }}</option>
                  </select>
                </div>
              </div>
            </div>
          </div>
        </div>

        <div class="flex shrink-0 items-center justify-end gap-2 border-t px-4 py-3">
          <Button variant="outline" size="sm" class="h-10 sm:h-8" @click="closeUserModal">{{ t('common.cancel') }}</Button>
          <Button
            size="sm"
            class="h-10 sm:h-8"
            :disabled="savingUser || draftUserRoles.length === 0"
            @click="saveUserAccess"
          >
            {{ savingUser ? t('common.saving') : t('settingsIam.saveChanges') }}
          </Button>
        </div>
      </div>
    </div>

    <!-- Edit Role Permissions Modal -->
    <div
      v-if="editingRole"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
    >
      <div class="flex max-h-[90dvh] w-full max-w-xl flex-col rounded-lg border bg-card shadow-lg">
        <div class="flex shrink-0 items-center justify-between gap-2 border-b px-4 py-3">
          <div class="min-w-0">
            <h3 class="truncate font-semibold">{{ t('settingsIam.editRoleTitle', { name: editingRole.name }) }}</h3>
            <p class="text-xs text-muted-foreground">
              {{ t('settingsIam.editRoleDesc') }}
            </p>
          </div>
          <Button size="icon" variant="ghost" class="size-10 sm:size-8" :aria-label="t('settingsIam.closeModalAria')" @click="closeRoleModal">
            <X class="size-4" />
          </Button>
        </div>

        <div class="min-h-0 flex-1 space-y-4 overflow-y-auto p-4">
          <div class="space-y-1.5">
            <Label for="edit-role-desc">{{ t('settingsIam.descriptionLabel') }}</Label>
            <Input id="edit-role-desc" v-model="draftRoleDescription" class="text-base sm:text-sm" />
          </div>

          <div class="space-y-3">
            <Label>{{ t('settingsIam.permissionsSelectedLabel', { selected: draftRolePerms.length, total: allPermissions.length }) }}</Label>
            <div v-for="section in groupedPermissions" :key="section.group" class="space-y-1.5">
              <div class="text-xs font-medium text-muted-foreground">{{ section.group }}</div>
              <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <label
                  v-for="perm in section.items"
                  :key="perm.key"
                  class="flex min-h-10 cursor-pointer items-start gap-2.5 rounded-md border px-3 py-2 hover:bg-muted/40"
                >
                  <input
                    type="checkbox"
                    class="mt-0.5 size-4 shrink-0 accent-primary"
                    :checked="draftRolePerms.includes(perm.key)"
                    @change="toggleDraftRolePerm(perm.key)"
                  />
                  <div class="min-w-0">
                    <div class="text-xs font-medium">{{ perm.label }}</div>
                    <div v-if="perm.description" class="text-[11px] text-muted-foreground">
                      {{ perm.description }}
                    </div>
                  </div>
                </label>
              </div>
            </div>
          </div>
        </div>

        <div class="flex shrink-0 items-center justify-end gap-2 border-t px-4 py-3">
          <Button variant="outline" size="sm" class="h-10 sm:h-8" @click="closeRoleModal">{{ t('common.cancel') }}</Button>
          <Button size="sm" class="h-10 sm:h-8" :disabled="savingRole" @click="saveRoleEdit">
            {{ savingRole ? t('common.saving') : t('settingsIam.saveRole') }}
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>

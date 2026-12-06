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
import PageTabs, { type PageTabItem } from '@/components/PageTabs.vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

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

interface PermissionMeta {
  key: string
  label: string
  description: string
  group: 'Library & Calendar' | 'Downloads & Queue' | 'System & Security'
}

const PERMISSION_META: Record<string, PermissionMeta> = {
  'library.view': {
    key: 'library.view',
    label: 'Browse Library',
    description: 'View movies, TV shows, anime, search results, and read-only Arr v3 data.',
    group: 'Library & Calendar',
  },
  'library.manage': {
    key: 'library.manage',
    label: 'Manage Library',
    description: 'Add, edit, monitor, rename, and manually match library items.',
    group: 'Library & Calendar',
  },
  'library.delete': {
    key: 'library.delete',
    label: 'Delete Media',
    description: 'Remove movies/series from Marquee and delete media files from disk.',
    group: 'Library & Calendar',
  },
  'calendar.view': {
    key: 'calendar.view',
    label: 'View Calendar',
    description: 'View upcoming releases, episodes, and Arr v3 calendar feeds.',
    group: 'Library & Calendar',
  },
  'queue.view': {
    key: 'queue.view',
    label: 'View Queue & History',
    description: 'Inspect active downloads, history, blocklist, and health status.',
    group: 'Downloads & Queue',
  },
  'queue.manage': {
    key: 'queue.manage',
    label: 'Manage Queue & Search',
    description: 'Trigger interactive grabs, retry/remove downloads, and manage blocklist.',
    group: 'Downloads & Queue',
  },
  'system.settings': {
    key: 'system.settings',
    label: 'System Settings',
    description: 'Configure libraries, indexers, download clients, auth providers, and network.',
    group: 'System & Security',
  },
  'system.users': {
    key: 'system.users',
    label: 'Users & Roles',
    description: 'Create, edit, disable, or delete users, roles, and permission overrides.',
    group: 'System & Security',
  },
  'system.audit': {
    key: 'system.audit',
    label: 'Audit Logs',
    description: 'View authentication and administrative audit history.',
    group: 'System & Security',
  },
}

const PERMISSION_GROUP_ORDER = [
  'Library & Calendar',
  'Downloads & Queue',
  'System & Security',
] as const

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
  { id: 'users', label: 'Users', icon: Users, count: users.value.length },
  { id: 'roles', label: 'Roles & Permissions', icon: Shield, count: roles.value.length },
])

const groupedPermissions = computed(() => {
  const groups = new Map<string, PermissionMeta[]>()
  for (const g of PERMISSION_GROUP_ORDER) {
    groups.set(g, [])
  }
  for (const key of allPermissions.value) {
    const meta: PermissionMeta = PERMISSION_META[key] ?? {
      key,
      label: key,
      description: '',
      group: 'System & Security',
    }
    const list = groups.get(meta.group) ?? []
    list.push(meta)
    groups.set(meta.group, list)
  }
  return Array.from(groups.entries())
    .filter(([, items]) => items.length > 0)
    .map(([group, items]) => ({ group, items }))
})

const editingUserIsSystemAdmin = computed(() => draftUserRoles.value.includes('Admin'))

function permissionLabel(key: string): string {
  if (key === '*') return 'All permissions (*)'
  return PERMISSION_META[key]?.label ?? key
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
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load IAM data'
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
    flash('User created.')
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to create user'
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
        ? `Updated ${username} and revoked their active sessions.`
        : `Updated access for ${username}.`,
    )
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to update user access'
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
    flash(user.disabled ? `Enabled ${user.username}.` : `Disabled ${user.username}.`)
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to toggle user'
  }
}

async function removeUser(user: UserItem) {
  error.value = null
  notice.value = null
  try {
    await apiFetch(`/api/v1/iam/users/${user.id}`, { method: 'DELETE' })
    confirmDeleteUserId.value = null
    flash(`Deleted user ${user.username}.`)
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete user'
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
        description: `Cloned from ${source.name}`,
        permissions: source.permissions.includes('*') ? allPermissions.value : source.permissions,
      }),
    })
    cloneName.value = ''
    flash('Custom role created.')
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to clone role'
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
    flash(`Updated role ${roleName}.`)
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to update role'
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
    flash(`Deleted role ${role.name}.`)
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete role'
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
      Loading users and roles…
    </div>

    <div
      v-else-if="!loadedOnce && error"
      class="flex flex-col gap-3 rounded-lg border border-destructive/40 bg-destructive/10 p-4 text-sm text-destructive sm:flex-row sm:items-center sm:justify-between"
    >
      <span>{{ error }}</span>
      <Button size="sm" variant="outline" class="h-10 shrink-0 sm:h-8" @click="load">
        <RefreshCw class="size-3.5" />
        Retry
      </Button>
    </div>

    <template v-if="loadedOnce">
      <PageTabs v-model="activeTab" :tabs="tabs" aria-label="Users and roles tabs" />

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
            Users
          </CardTitle>
          <CardDescription>
            Manage local and SSO-provisioned accounts, roles, password resets, and per-user permission overrides. Last-admin protection prevents locking yourself out.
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
                  {{ u.disabled ? 'Disabled' : 'Active' }}
                </Badge>
              </div>
              <div class="flex flex-wrap gap-1.5">
                <Badge v-for="r in u.roles" :key="r" variant="secondary" class="text-xs">
                  {{ r }}
                </Badge>
                <Badge v-if="overrideCount(u) > 0" variant="outline" class="text-xs">
                  {{ overrideCount(u) }} override{{ overrideCount(u) === 1 ? '' : 's' }}
                </Badge>
              </div>
              <div v-if="confirmDeleteUserId === u.id" class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-destructive/40 bg-destructive/10 p-2 text-xs">
                <span class="font-medium text-destructive">Delete {{ u.username }}?</span>
                <div class="flex gap-2">
                  <Button size="sm" variant="ghost" class="h-9" @click="confirmDeleteUserId = null">
                    Cancel
                  </Button>
                  <Button size="sm" variant="destructive" class="h-9" @click="removeUser(u)">
                    Confirm Delete
                  </Button>
                </div>
              </div>
              <div v-else class="flex flex-wrap items-center gap-2 pt-1">
                <Button size="sm" variant="outline" class="h-10" @click="openUserModal(u)">
                  <Shield class="size-3.5" />
                  Manage
                </Button>
                <Button size="sm" variant="outline" class="h-10" @click="toggleUserDisabled(u)">
                  {{ u.disabled ? 'Enable' : 'Disable' }}
                </Button>
                <Button
                  size="icon"
                  variant="ghost"
                  class="size-10"
                  :aria-label="`Delete user ${u.username}`"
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
                  <th class="pb-2 pr-3">User</th>
                  <th class="pb-2 pr-3">Roles &amp; Overrides</th>
                  <th class="pb-2 pr-3">Status</th>
                  <th class="pb-2 text-right">Actions</th>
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
                        {{ overrideCount(u) }} override{{ overrideCount(u) === 1 ? '' : 's' }}
                      </Badge>
                    </div>
                  </td>
                  <td class="py-2.5 pr-3">
                    <Badge
                      :variant="u.disabled ? 'destructive' : 'secondary'"
                      class="text-xs"
                      :class="u.disabled ? '' : 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-400'"
                    >
                      {{ u.disabled ? 'Disabled' : 'Active' }}
                    </Badge>
                  </td>
                  <td class="py-2.5 text-right whitespace-nowrap">
                    <div v-if="confirmDeleteUserId === u.id" class="inline-flex items-center gap-2">
                      <span class="text-xs font-medium text-destructive">Delete?</span>
                      <Button size="sm" variant="ghost" @click="confirmDeleteUserId = null">Cancel</Button>
                      <Button size="sm" variant="destructive" @click="removeUser(u)">Confirm</Button>
                    </div>
                    <div v-else class="inline-flex items-center gap-2">
                      <Button size="sm" variant="outline" @click="openUserModal(u)">
                        <Shield class="size-3.5" />
                        Manage
                      </Button>
                      <Button size="sm" variant="outline" @click="toggleUserDisabled(u)">
                        {{ u.disabled ? 'Enable' : 'Disable' }}
                      </Button>
                      <Button
                        size="icon"
                        variant="ghost"
                        class="size-8"
                        :aria-label="`Delete user ${u.username}`"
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
              placeholder="Username"
              class="text-base sm:text-sm"
              required
            />
            <Input
              v-model="newEmail"
              type="email"
              placeholder="Email (optional)"
              class="text-base sm:text-sm"
            />
            <div class="relative">
              <Input
                v-model="newPassword"
                :type="showNewPassword ? 'text' : 'password'"
                placeholder="Password (min 8)"
                class="pr-10 text-base sm:text-sm"
                minlength="8"
                required
              />
              <button
                type="button"
                class="absolute inset-y-0 right-0 flex w-10 items-center justify-center text-muted-foreground hover:text-foreground cursor-pointer"
                :aria-label="showNewPassword ? 'Hide password' : 'Show password'"
                @click="showNewPassword = !showNewPassword"
              >
                <EyeOff v-if="showNewPassword" class="size-4" />
                <Eye v-else class="size-4" />
              </button>
            </div>
            <select
              v-model="newRole"
              aria-label="Role for new user"
              class="h-10 rounded-md border border-input bg-background px-2 text-base sm:h-9 sm:text-sm"
            >
              <option v-for="r in roles" :key="r.id" :value="r.name">{{ r.name }}</option>
            </select>
            <Button type="submit" size="sm" class="h-10 sm:h-9" :disabled="creatingUser">
              <Plus class="size-3.5" />
              {{ creatingUser ? 'Adding…' : 'Add User' }}
            </Button>
          </form>
        </CardContent>
      </Card>

      <!-- TAB 2: Roles & Permissions -->
      <Card v-else-if="activeTab === 'roles'">
        <CardHeader class="p-4 sm:p-6">
          <CardTitle class="flex items-center gap-2 text-base">
            <Shield class="size-4 text-muted-foreground" />
            Roles &amp; Presets
          </CardTitle>
          <CardDescription>
            Built-in Admin, Moderator, User, and Viewer roles plus custom roles. Click Edit to customize permissions on any non-system role.
          </CardDescription>
        </CardHeader>
        <CardContent class="space-y-4 p-4 pt-0 sm:p-6 sm:pt-0">
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div v-for="r in roles" :key="r.id" class="space-y-2 rounded-lg border bg-background/50 p-3">
              <div class="flex items-center justify-between gap-2">
                <div class="flex min-w-0 flex-wrap items-center gap-2">
                  <span class="truncate font-medium">{{ r.name }}</span>
                  <Badge v-if="r.is_system" variant="secondary" class="text-[10px]">Locked</Badge>
                  <Badge v-else-if="r.is_builtin" variant="outline" class="text-[10px]">Built-in</Badge>
                </div>
                <div v-if="confirmDeleteRoleId === r.id" class="flex items-center gap-1.5 shrink-0">
                  <Button size="sm" variant="ghost" class="h-8" @click="confirmDeleteRoleId = null">
                    Cancel
                  </Button>
                  <Button size="sm" variant="destructive" class="h-8" @click="deleteRole(r)">
                    Delete
                  </Button>
                </div>
                <div v-else class="flex shrink-0 items-center gap-1">
                  <Button
                    v-if="!r.is_system"
                    size="sm"
                    variant="ghost"
                    class="h-10 sm:h-8"
                    :aria-label="`Edit role ${r.name}`"
                    @click="openRoleModal(r)"
                  >
                    <Pencil class="size-3.5" />
                    <span class="sr-only sm:not-sr-only">Edit</span>
                  </Button>
                  <Button
                    v-if="!r.is_builtin"
                    size="icon"
                    variant="ghost"
                    class="size-10 sm:size-8"
                    :aria-label="`Delete role ${r.name}`"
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
              <Label for="clone-role-name">New Custom Role Name</Label>
              <Input
                id="clone-role-name"
                v-model="cloneName"
                placeholder="e.g. Library Operator"
                class="text-base sm:text-sm"
                required
              />
            </div>
            <div class="min-w-[160px] space-y-1">
              <Label for="clone-role-from">Clone From Preset</Label>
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
              {{ cloningRole ? 'Cloning…' : 'Clone Role' }}
            </Button>
          </form>
        </CardContent>
      </Card>
    </template>

    <!-- Manage User Modal -->
    <div
      v-if="editingUser"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
      @click.self="closeUserModal"
    >
      <div class="flex max-h-[90dvh] w-full max-w-xl flex-col rounded-lg border bg-card shadow-lg">
        <div class="flex shrink-0 items-center justify-between gap-2 border-b px-4 py-3">
          <div class="min-w-0">
            <h3 class="truncate font-semibold">Manage User — {{ editingUser.username }}</h3>
            <p class="text-xs text-muted-foreground">
              Update account details, assigned roles, and per-user permission overrides.
            </p>
          </div>
          <Button size="icon" variant="ghost" class="size-10 sm:size-8" aria-label="Close modal" @click="closeUserModal">
            <X class="size-4" />
          </Button>
        </div>

        <div class="min-h-0 flex-1 space-y-5 overflow-y-auto p-4">
          <!-- Account Details (Email & Password Reset) -->
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="edit-user-email">Email</Label>
              <Input
                id="edit-user-email"
                v-model="draftUserEmail"
                type="email"
                placeholder="user@example.com"
                class="text-base sm:text-sm"
              />
            </div>
            <div class="space-y-1.5">
              <Label for="edit-user-password">Reset Local Password</Label>
              <div class="relative">
                <Input
                  id="edit-user-password"
                  v-model="draftUserNewPassword"
                  :type="showDraftPassword ? 'text' : 'password'"
                  placeholder="Leave blank to keep unchanged"
                  class="pr-10 text-base sm:text-sm"
                />
                <button
                  type="button"
                  class="absolute inset-y-0 right-0 flex w-10 items-center justify-center text-muted-foreground hover:text-foreground cursor-pointer"
                  :aria-label="showDraftPassword ? 'Hide password' : 'Show password'"
                  @click="showDraftPassword = !showDraftPassword"
                >
                  <EyeOff v-if="showDraftPassword" class="size-4" />
                  <Eye v-else class="size-4" />
                </button>
              </div>
              <p class="text-[11px] text-muted-foreground">
                Minimum 8 characters. Resetting revokes the user's active sessions.
              </p>
            </div>
          </div>

          <!-- Assigned Roles -->
          <div class="space-y-2 border-t pt-4">
            <Label>Assigned Roles (at least one required)</Label>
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
              <Label>Permission Overrides</Label>
              <p class="text-xs text-muted-foreground">
                Explicitly grant or deny individual permissions on top of assigned roles.
                <span v-if="editingUserIsSystemAdmin">
                  System Admin permissions cannot be stripped via Deny overrides.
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
                    :aria-label="`Override for ${perm.key}`"
                    class="h-10 rounded-md border border-input bg-background px-2 text-base sm:h-8 sm:text-xs"
                    @change="setOverrideState(perm.key, ($event.target as HTMLSelectElement).value as 'inherit' | 'grant' | 'deny')"
                  >
                    <option value="inherit">Inherit</option>
                    <option value="grant">Grant</option>
                    <option value="deny" :disabled="editingUserIsSystemAdmin">Deny</option>
                  </select>
                </div>
              </div>
            </div>
          </div>
        </div>

        <div class="flex shrink-0 items-center justify-end gap-2 border-t px-4 py-3">
          <Button variant="outline" size="sm" class="h-10 sm:h-8" @click="closeUserModal">Cancel</Button>
          <Button
            size="sm"
            class="h-10 sm:h-8"
            :disabled="savingUser || draftUserRoles.length === 0"
            @click="saveUserAccess"
          >
            {{ savingUser ? 'Saving…' : 'Save Changes' }}
          </Button>
        </div>
      </div>
    </div>

    <!-- Edit Role Permissions Modal -->
    <div
      v-if="editingRole"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
      @click.self="closeRoleModal"
    >
      <div class="flex max-h-[90dvh] w-full max-w-xl flex-col rounded-lg border bg-card shadow-lg">
        <div class="flex shrink-0 items-center justify-between gap-2 border-b px-4 py-3">
          <div class="min-w-0">
            <h3 class="truncate font-semibold">Edit Role — {{ editingRole.name }}</h3>
            <p class="text-xs text-muted-foreground">
              Update role description and granted permissions.
            </p>
          </div>
          <Button size="icon" variant="ghost" class="size-10 sm:size-8" aria-label="Close modal" @click="closeRoleModal">
            <X class="size-4" />
          </Button>
        </div>

        <div class="min-h-0 flex-1 space-y-4 overflow-y-auto p-4">
          <div class="space-y-1.5">
            <Label for="edit-role-desc">Description</Label>
            <Input id="edit-role-desc" v-model="draftRoleDescription" class="text-base sm:text-sm" />
          </div>

          <div class="space-y-3">
            <Label>Permissions ({{ draftRolePerms.length }} of {{ allPermissions.length }} selected)</Label>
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
          <Button variant="outline" size="sm" class="h-10 sm:h-8" @click="closeRoleModal">Cancel</Button>
          <Button size="sm" class="h-10 sm:h-8" :disabled="savingRole" @click="saveRoleEdit">
            {{ savingRole ? 'Saving…' : 'Save Role' }}
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>

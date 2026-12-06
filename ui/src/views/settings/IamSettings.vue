<script setup lang="ts">
import { Copy, Pencil, Plus, Shield, Trash2, Users, X } from 'lucide-vue-next'
import { computed, onMounted, ref } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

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

const users = ref<UserItem[]>([])
const roles = ref<RoleItem[]>([])
const allPermissions = ref<string[]>([])
const error = ref<string | null>(null)
const notice = ref<string | null>(null)

const newUsername = ref('')
const newEmail = ref('')
const newPassword = ref('')
const newRole = ref('User')

const cloneName = ref('')
const cloneFrom = ref('User')

// User Access Modal (multi-role + permission overrides)
const editingUser = ref<UserItem | null>(null)
const draftUserRoles = ref<string[]>([])
const draftGrantPerms = ref<string[]>([])
const draftDenyPerms = ref<string[]>([])
const savingUser = ref(false)

// Role Edit Modal (description + permissions)
const editingRole = ref<RoleItem | null>(null)
const draftRoleDescription = ref('')
const draftRolePerms = ref<string[]>([])
const savingRole = ref(false)

const editingUserIsSystemAdmin = computed(() =>
  draftUserRoles.value.includes('Admin'),
)

async function load() {
  error.value = null
  try {
    const [u, r] = await Promise.all([
      apiFetch<UserItem[]>('/api/v1/iam/users'),
      apiFetch<{ roles: RoleItem[]; all_permissions: string[] }>('/api/v1/iam/roles'),
    ])
    users.value = u
    roles.value = r.roles
    allPermissions.value = r.all_permissions
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to load IAM data'
  }
}

onMounted(load)

async function createUser() {
  error.value = null
  notice.value = null
  try {
    await apiFetch('/api/v1/iam/users', {
      method: 'POST',
      body: JSON.stringify({
        username: newUsername.value,
        email: newEmail.value || null,
        password: newPassword.value,
        role_names: [newRole.value],
      }),
    })
    newUsername.value = ''
    newEmail.value = ''
    newPassword.value = ''
    notice.value = 'User created.'
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to create user'
  }
}

function openUserModal(user: UserItem) {
  error.value = null
  notice.value = null
  editingUser.value = user
  draftUserRoles.value = [...user.roles]
  draftGrantPerms.value = [...(user.policy_overrides?.grant_permissions ?? [])]
  draftDenyPerms.value = [...(user.policy_overrides?.deny_permissions ?? [])]
}

function closeUserModal() {
  editingUser.value = null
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
    const hasOverrides =
      draftGrantPerms.value.length > 0 || draftDenyPerms.value.length > 0
    await apiFetch(`/api/v1/iam/users/${editingUser.value.id}`, {
      method: 'PATCH',
      body: JSON.stringify({
        role_names: draftUserRoles.value,
        policy_overrides: hasOverrides
          ? {
              grant_permissions: draftGrantPerms.value,
              deny_permissions: draftDenyPerms.value,
            }
          : null,
      }),
    })
    const username = editingUser.value.username
    closeUserModal()
    notice.value = `Updated access for ${username}.`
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
    notice.value = `Deleted user ${user.username}.`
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
    notice.value = 'Custom role created.'
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to clone role'
  }
}

function openRoleModal(role: RoleItem) {
  if (role.is_system) return
  error.value = null
  notice.value = null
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
    notice.value = `Updated role ${roleName}.`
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
    notice.value = `Deleted role ${role.name}.`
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
  <div class="space-y-6">
    <div
      v-if="error"
      class="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive"
    >
      {{ error }}
    </div>
    <div
      v-if="notice"
      class="rounded-md border border-emerald-500/40 bg-emerald-500/10 p-3 text-sm text-emerald-400"
    >
      {{ notice }}
    </div>

    <!-- Users -->
    <Card>
      <CardHeader>
        <CardTitle class="flex items-center gap-2">
          <Users class="size-4" />
          Users
        </CardTitle>
        <CardDescription>
          Manage local and provisioned users, multi-role assignments, and per-user permission overrides. Last-admin protection prevents locking yourself out.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <!-- Mobile stacked cards -->
        <div class="space-y-3 md:hidden">
          <div
            v-for="u in users"
            :key="u.id"
            class="rounded-lg border bg-background/50 p-3 space-y-2.5"
          >
            <div class="flex items-start justify-between gap-2">
              <div class="min-w-0 flex-1">
                <div class="font-medium truncate">{{ u.username }}</div>
                <div v-if="u.email" class="text-xs text-muted-foreground break-all">{{ u.email }}</div>
              </div>
              <Badge :variant="u.disabled ? 'destructive' : 'success'" class="shrink-0">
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
            <div class="flex flex-wrap items-center gap-2 pt-1">
              <Button size="sm" variant="outline" class="min-h-10" @click="openUserModal(u)">
                <Shield class="size-3.5" />
                Access
              </Button>
              <Button size="sm" variant="outline" class="min-h-10" @click="toggleUserDisabled(u)">
                {{ u.disabled ? 'Enable' : 'Disable' }}
              </Button>
              <Button
                size="sm"
                variant="ghost"
                class="min-h-10"
                :aria-label="`Delete user ${u.username}`"
                @click="removeUser(u)"
              >
                <Trash2 class="size-4 text-destructive" />
              </Button>
            </div>
          </div>
        </div>

        <!-- Desktop table -->
        <div class="hidden md:block overflow-x-auto">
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
                  <Badge :variant="u.disabled ? 'destructive' : 'success'">
                    {{ u.disabled ? 'Disabled' : 'Active' }}
                  </Badge>
                </td>
                <td class="py-2.5 text-right space-x-2 whitespace-nowrap">
                  <Button size="sm" variant="outline" @click="openUserModal(u)">
                    <Shield class="size-3.5" />
                    Access
                  </Button>
                  <Button size="sm" variant="outline" @click="toggleUserDisabled(u)">
                    {{ u.disabled ? 'Enable' : 'Disable' }}
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    :aria-label="`Delete user ${u.username}`"
                    @click="removeUser(u)"
                  >
                    <Trash2 class="size-3.5 text-destructive" />
                  </Button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>

        <form class="grid grid-cols-1 gap-3 border-t pt-4 sm:grid-cols-2 lg:grid-cols-5" @submit.prevent="createUser">
          <Input v-model="newUsername" placeholder="Username" class="text-base sm:text-sm" required />
          <Input v-model="newEmail" type="email" placeholder="Email (optional)" class="text-base sm:text-sm" />
          <Input
            v-model="newPassword"
            type="password"
            placeholder="Password (min 8)"
            class="text-base sm:text-sm"
            minlength="8"
            required
          />
          <select
            v-model="newRole"
            class="h-10 sm:h-9 rounded-md border border-input bg-background px-2 text-base sm:text-sm"
          >
            <option v-for="r in roles" :key="r.id" :value="r.name">{{ r.name }}</option>
          </select>
          <Button type="submit" size="sm" class="min-h-10 sm:min-h-9">
            <Plus class="size-3.5" />
            Add User
          </Button>
        </form>
      </CardContent>
    </Card>

    <!-- Roles -->
    <Card>
      <CardHeader>
        <CardTitle>Roles &amp; Presets</CardTitle>
        <CardDescription>
          Built-in Admin, Moderator, User, and Viewer roles plus custom roles. Click Edit to customize permissions on non-system roles.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div v-for="r in roles" :key="r.id" class="rounded-lg border bg-background/50 p-3 space-y-2">
            <div class="flex items-center justify-between gap-2">
              <div class="flex flex-wrap items-center gap-2 min-w-0">
                <span class="font-medium truncate">{{ r.name }}</span>
                <Badge v-if="r.is_system" variant="secondary" class="text-[10px]">Locked</Badge>
                <Badge v-else-if="r.is_builtin" variant="outline" class="text-[10px]">Built-in</Badge>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <Button
                  v-if="!r.is_system"
                  size="sm"
                  variant="ghost"
                  class="min-h-9 sm:min-h-8"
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
                  class="size-9 sm:size-8"
                  :aria-label="`Delete role ${r.name}`"
                  @click="deleteRole(r)"
                >
                  <Trash2 class="size-3.5 text-destructive" />
                </Button>
              </div>
            </div>
            <p class="text-xs text-muted-foreground">{{ r.description }}</p>
            <div class="flex flex-wrap gap-1">
              <Badge v-for="p in r.permissions.slice(0, 6)" :key="p" variant="outline" class="font-mono text-[10px]">
                {{ p }}
              </Badge>
              <Badge v-if="r.permissions.length > 6" variant="secondary" class="text-[10px]">
                +{{ r.permissions.length - 6 }} more
              </Badge>
            </div>
          </div>
        </div>

        <form class="flex flex-wrap items-end gap-3 border-t pt-4" @submit.prevent="cloneRole">
          <div class="space-y-1 flex-1 min-w-[180px]">
            <Label>New Custom Role Name</Label>
            <Input v-model="cloneName" placeholder="e.g. 4K VIP" class="text-base sm:text-sm" required />
          </div>
          <div class="space-y-1 min-w-[160px]">
            <Label>Clone From Preset</Label>
            <select
              v-model="cloneFrom"
              class="flex h-10 sm:h-9 w-full rounded-md border border-input bg-background px-3 text-base sm:text-sm"
            >
              <option v-for="r in roles" :key="r.id" :value="r.name">{{ r.name }}</option>
            </select>
          </div>
          <Button type="submit" size="sm" class="min-h-10 sm:min-h-9">
            <Copy class="size-3.5" />
            Clone Role
          </Button>
        </form>
      </CardContent>
    </Card>

    <!-- Manage User Access Modal -->
    <div
      v-if="editingUser"
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
      @click.self="closeUserModal"
    >
      <div class="flex max-h-[90dvh] w-full max-w-xl flex-col rounded-lg border bg-card shadow-lg">
        <div class="flex items-center justify-between gap-2 border-b px-4 py-3 shrink-0">
          <div class="min-w-0">
            <h3 class="font-semibold truncate">Manage Access — {{ editingUser.username }}</h3>
            <p class="text-xs text-muted-foreground">
              Assign one or more roles and optional per-user permission overrides.
            </p>
          </div>
          <Button size="icon" variant="ghost" aria-label="Close modal" @click="closeUserModal">
            <X class="size-4" />
          </Button>
        </div>

        <div class="flex-1 min-h-0 overflow-y-auto p-4 space-y-5">
          <!-- Assigned Roles -->
          <div class="space-y-2">
            <Label>Assigned Roles (at least one required)</Label>
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <label
                v-for="r in roles"
                :key="r.id"
                class="flex items-center gap-2.5 rounded-md border px-3 py-2 text-sm cursor-pointer hover:bg-muted/40"
              >
                <input
                  type="checkbox"
                  class="size-4 accent-primary"
                  :checked="draftUserRoles.includes(r.name)"
                  :disabled="draftUserRoles.includes(r.name) && draftUserRoles.length <= 1"
                  @change="toggleDraftUserRole(r.name)"
                />
                <span class="font-medium truncate">{{ r.name }}</span>
              </label>
            </div>
          </div>

          <!-- Per-User Permission Overrides -->
          <div class="space-y-2">
            <div class="space-y-0.5">
              <Label>Permission Overrides</Label>
              <p class="text-xs text-muted-foreground">
                Explicitly grant or deny individual permissions on top of assigned roles.
                <span v-if="editingUserIsSystemAdmin">
                  System Admin permissions cannot be stripped via Deny overrides.
                </span>
              </p>
            </div>
            <div class="divide-y rounded-md border">
              <div
                v-for="perm in allPermissions"
                :key="perm"
                class="flex flex-wrap items-center justify-between gap-2 px-3 py-2"
              >
                <code class="text-xs font-mono">{{ perm }}</code>
                <select
                  :value="getOverrideState(perm)"
                  :aria-label="`Override for ${perm}`"
                  class="h-9 sm:h-8 rounded-md border border-input bg-background px-2 text-base sm:text-xs"
                  @change="setOverrideState(perm, ($event.target as HTMLSelectElement).value as 'inherit' | 'grant' | 'deny')"
                >
                  <option value="inherit">Inherit</option>
                  <option value="grant">Grant</option>
                  <option value="deny" :disabled="editingUserIsSystemAdmin">Deny</option>
                </select>
              </div>
            </div>
          </div>
        </div>

        <div class="flex items-center justify-end gap-2 border-t px-4 py-3 shrink-0">
          <Button variant="outline" size="sm" @click="closeUserModal">Cancel</Button>
          <Button size="sm" :disabled="savingUser || draftUserRoles.length === 0" @click="saveUserAccess">
            {{ savingUser ? 'Saving...' : 'Save Access' }}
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
        <div class="flex items-center justify-between gap-2 border-b px-4 py-3 shrink-0">
          <div class="min-w-0">
            <h3 class="font-semibold truncate">Edit Role — {{ editingRole.name }}</h3>
            <p class="text-xs text-muted-foreground">
              Update role description and granted permissions.
            </p>
          </div>
          <Button size="icon" variant="ghost" aria-label="Close modal" @click="closeRoleModal">
            <X class="size-4" />
          </Button>
        </div>

        <div class="flex-1 min-h-0 overflow-y-auto p-4 space-y-4">
          <div class="space-y-1.5">
            <Label>Description</Label>
            <Input v-model="draftRoleDescription" class="text-base sm:text-sm" />
          </div>

          <div class="space-y-2">
            <Label>Permissions ({{ draftRolePerms.length }} selected)</Label>
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <label
                v-for="perm in allPermissions"
                :key="perm"
                class="flex items-center gap-2.5 rounded-md border px-3 py-2 text-xs font-mono cursor-pointer hover:bg-muted/40"
              >
                <input
                  type="checkbox"
                  class="size-4 accent-primary"
                  :checked="draftRolePerms.includes(perm)"
                  @change="toggleDraftRolePerm(perm)"
                />
                <span class="truncate">{{ perm }}</span>
              </label>
            </div>
          </div>
        </div>

        <div class="flex items-center justify-end gap-2 border-t px-4 py-3 shrink-0">
          <Button variant="outline" size="sm" @click="closeRoleModal">Cancel</Button>
          <Button size="sm" :disabled="savingRole" @click="saveRoleEdit">
            {{ savingRole ? 'Saving...' : 'Save Role' }}
          </Button>
        </div>
      </div>
    </div>
  </div>
</template>

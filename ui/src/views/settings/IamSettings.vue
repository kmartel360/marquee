<script setup lang="ts">
import { Copy, Plus, Trash2, Users } from 'lucide-vue-next'
import { onMounted, ref } from 'vue'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ApiError, apiFetch } from '@/lib/api'

interface UserItem {
  id: string
  username: string
  email: string | null
  disabled: boolean
  roles: string[]
  created_at: string
}

interface RoleItem {
  id: string
  name: string
  description: string
  is_system: boolean
  permissions: string[]
}

const users = ref<UserItem[]>([])
const roles = ref<RoleItem[]>([])
const allPermissions = ref<string[]>([])
const error = ref<string | null>(null)

const newUsername = ref('')
const newEmail = ref('')
const newPassword = ref('')
const newRole = ref('User')

const cloneName = ref('')
const cloneFrom = ref('User')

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
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to create user'
  }
}

async function changeUserRole(user: UserItem, roleName: string) {
  error.value = null
  try {
    await apiFetch(`/api/v1/iam/users/${user.id}`, {
      method: 'PATCH',
      body: JSON.stringify({ role_names: [roleName] }),
    })
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to update role'
    await load()
  }
}

async function toggleUserDisabled(user: UserItem) {
  error.value = null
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
  try {
    await apiFetch(`/api/v1/iam/users/${user.id}`, { method: 'DELETE' })
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete user'
  }
}

async function cloneRole() {
  error.value = null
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
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to clone role'
  }
}

async function deleteRole(role: RoleItem) {
  error.value = null
  try {
    await apiFetch(`/api/v1/iam/roles/${role.id}`, { method: 'DELETE' })
    await load()
  } catch (err) {
    error.value = err instanceof ApiError ? err.displayMessage() : 'Failed to delete role'
  }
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

    <!-- Users -->
    <Card>
      <CardHeader>
        <CardTitle class="flex items-center gap-2">
          <Users class="size-4" />
          Users
        </CardTitle>
        <CardDescription>
          Manage local and provisioned users. Last-admin protection prevents locking yourself out.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="overflow-x-auto">
          <table class="w-full text-sm">
            <thead>
              <tr class="border-b text-left text-xs text-muted-foreground">
                <th class="pb-2">User</th>
                <th class="pb-2">Role</th>
                <th class="pb-2">Status</th>
                <th class="pb-2 text-right">Actions</th>
              </tr>
            </thead>
            <tbody class="divide-y">
              <tr v-for="u in users" :key="u.id">
                <td class="py-2.5">
                  <div class="font-medium">{{ u.username }}</div>
                  <div v-if="u.email" class="text-xs text-muted-foreground">{{ u.email }}</div>
                </td>
                <td class="py-2.5">
                  <select
                    :value="u.roles[0] ?? 'User'"
                    class="h-8 rounded-md border border-input bg-background px-2 text-xs"
                    @change="changeUserRole(u, ($event.target as HTMLSelectElement).value)"
                  >
                    <option v-for="r in roles" :key="r.id" :value="r.name">{{ r.name }}</option>
                  </select>
                </td>
                <td class="py-2.5">
                  <Badge :variant="u.disabled ? 'destructive' : 'success'">
                    {{ u.disabled ? 'Disabled' : 'Active' }}
                  </Badge>
                </td>
                <td class="py-2.5 text-right space-x-2">
                  <Button size="sm" variant="outline" @click="toggleUserDisabled(u)">
                    {{ u.disabled ? 'Enable' : 'Disable' }}
                  </Button>
                  <Button size="sm" variant="ghost" @click="removeUser(u)">
                    <Trash2 class="size-3.5 text-destructive" />
                  </Button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>

        <form class="grid gap-3 border-t pt-4 sm:grid-cols-5" @submit.prevent="createUser">
          <Input v-model="newUsername" placeholder="Username" required />
          <Input v-model="newEmail" type="email" placeholder="Email (optional)" />
          <Input v-model="newPassword" type="password" placeholder="Password (min 8)" minlength="8" required />
          <select
            v-model="newRole"
            class="h-9 rounded-md border border-input bg-background px-2 text-sm"
          >
            <option v-for="r in roles" :key="r.id" :value="r.name">{{ r.name }}</option>
          </select>
          <Button type="submit" size="sm">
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
          Built-in Admin, Moderator, User, and Viewer roles plus custom roles cloned from presets.
        </CardDescription>
      </CardHeader>
      <CardContent class="space-y-4">
        <div class="grid gap-3 sm:grid-cols-2">
          <div v-for="r in roles" :key="r.id" class="rounded-lg border bg-background/50 p-3 space-y-2">
            <div class="flex items-center justify-between">
              <div class="flex items-center gap-2">
                <span class="font-medium">{{ r.name }}</span>
                <Badge v-if="r.is_system" variant="secondary" class="text-[10px]">Locked</Badge>
              </div>
              <Button v-if="!r.is_system" size="icon" variant="ghost" @click="deleteRole(r)">
                <Trash2 class="size-3.5 text-destructive" />
              </Button>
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
          <div class="space-y-1">
            <Label>New Custom Role Name</Label>
            <Input v-model="cloneName" placeholder="e.g. 4K VIP" required />
          </div>
          <div class="space-y-1">
            <Label>Clone From Preset</Label>
            <select
              v-model="cloneFrom"
              class="flex h-9 rounded-md border border-input bg-background px-3 text-sm"
            >
              <option v-for="r in roles" :key="r.id" :value="r.name">{{ r.name }}</option>
            </select>
          </div>
          <Button type="submit" size="sm">
            <Copy class="size-3.5" />
            Clone Role
          </Button>
        </form>
      </CardContent>
    </Card>
  </div>
</template>

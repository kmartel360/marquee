import { config } from '@vue/test-utils'
import { createTestI18n } from '@/i18n'

// Register vue-i18n globally for all component unit tests so views using
// `useI18n()` or `$t()` mount cleanly without per-test boilerplate.
config.global.plugins.push(createTestI18n())
